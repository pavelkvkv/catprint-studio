//! End-to-end tests of the print manager using an in-memory transport.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cprint_doc::PackedRaster;
use cprint_printer::proto::{density, feed, raster_header, INIT, STATUS_QUERY};
use cprint_printer::{
    JobOptions, JobOutcome, PrinterCommand, PrinterEvent, PrinterService, PrinterState, Transport,
    TransportError,
};

const STATUS_REPLY: &[u8] = b"HV=H1.0,SV=V1.01,VOLT=8200mv,DPI=384,\x00";

#[derive(Debug)]
struct MockState {
    connected: bool,
    connect_calls: usize,
    writes: Vec<Vec<u8>>,
    responses: VecDeque<Vec<u8>>,
    fail_write_at: Option<usize>,
    connect_fails: bool,
}

impl MockState {
    fn new() -> Self {
        Self {
            connected: false,
            connect_calls: 0,
            writes: Vec::new(),
            responses: VecDeque::from(vec![STATUS_REPLY.to_vec()]),
            fail_write_at: None,
            connect_fails: false,
        }
    }
}

#[derive(Clone)]
struct Gate {
    at_write: usize,
    notify: Sender<()>,
    release: Arc<Mutex<Receiver<()>>>,
}

#[derive(Clone)]
struct MockTransport {
    state: Arc<Mutex<MockState>>,
    gate: Option<Gate>,
}

impl MockTransport {
    fn new(state: Arc<Mutex<MockState>>, gate: Option<Gate>) -> Self {
        Self { state, gate }
    }
}

impl Transport for MockTransport {
    fn connect(&mut self) -> Result<(), TransportError> {
        let mut state = self.state.lock().unwrap();
        state.connect_calls += 1;
        if state.connect_fails {
            Err(TransportError::Connect("устройство занято".to_owned()))
        } else {
            state.connected = true;
            Ok(())
        }
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), TransportError> {
        let index = {
            let mut state = self.state.lock().unwrap();
            let index = state.writes.len() + 1;
            if state.fail_write_at == Some(index) {
                state.connected = false;
                return Err(TransportError::Io(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "разрыв RFCOMM",
                )));
            }
            if !state.connected {
                return Err(TransportError::NotConnected);
            }
            state.writes.push(data.to_vec());
            index
        };
        if let Some(gate) = &self.gate {
            if gate.at_write == index {
                let _ = gate.notify.send(());
                let _ = gate
                    .release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(3));
            }
        }
        Ok(())
    }

    fn read_timeout(
        &mut self,
        buf: &mut [u8],
        _timeout: Duration,
    ) -> Result<usize, TransportError> {
        let state = self.state.lock().unwrap();
        if !state.connected {
            return Err(TransportError::NotConnected);
        }
        let Some(reply) = state.responses.front() else {
            return Ok(0);
        };
        let count = reply.len().min(buf.len());
        buf[..count].copy_from_slice(&reply[..count]);
        Ok(count)
    }

    fn disconnect(&mut self) {
        self.state.lock().unwrap().connected = false;
    }

    fn is_connected(&self) -> bool {
        self.state.lock().unwrap().connected
    }
}

fn factory(
    state: Arc<Mutex<MockState>>,
    gate: Option<Gate>,
) -> impl Fn(&str, u8) -> Box<dyn Transport> + Send + 'static {
    move |_mac, _channel| Box::new(MockTransport::new(state.clone(), gate.clone()))
}

fn service_with(state: &Arc<Mutex<MockState>>, gate: Option<Gate>) -> PrinterService {
    PrinterService::spawn(factory(state.clone(), gate))
}

fn raster(rows: u16) -> PackedRaster {
    let data: Vec<u8> = (0..rows)
        .flat_map(|row| [row as u8, 0xA5 ^ row as u8])
        .collect();
    PackedRaster::new(2, rows, data).unwrap()
}

fn options() -> JobOptions {
    JobOptions {
        width_dots: 16,
        chunk_bytes: 2,
        chunk_pause: Duration::ZERO,
        feed_lines: 3,
        ..JobOptions::default()
    }
}

fn collect_until(
    service: &PrinterService,
    done: impl Fn(&PrinterEvent) -> bool,
) -> Vec<PrinterEvent> {
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(event) = service.recv_timeout(Duration::from_millis(50)) {
            let finished = done(&event);
            events.push(event);
            if finished {
                return events;
            }
        }
    }
    panic!("timed out waiting for the expected printer event: {events:?}")
}

fn wait_for_finished(service: &PrinterService) -> Vec<PrinterEvent> {
    collect_until(service, |event| {
        matches!(event, PrinterEvent::JobFinished(_))
    })
}

#[test]
fn successful_job_sends_exact_bytes_and_progress() {
    let state = Arc::new(Mutex::new(MockState::new()));
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });

    let image = raster(16);
    let opts = options();
    service.send(PrinterCommand::Print {
        raster: image.clone(),
        opts,
    });
    let events = wait_for_finished(&service);

    assert_eq!(events[0], PrinterEvent::State(PrinterState::Connecting));
    assert!(events.contains(&PrinterEvent::State(PrinterState::Ready)));
    assert!(events.contains(&PrinterEvent::State(PrinterState::Printing)));
    assert!(
        events.contains(&PrinterEvent::Status(cprint_printer::StatusInfo {
            hv: Some("H1.0".into()),
            sv: Some("V1.01".into()),
            volt_mv: Some(8200),
            dpi: Some(384),
        }))
    );
    let progress: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PrinterEvent::Progress {
                sent_rows,
                total_rows,
            } => Some((*sent_rows, *total_rows)),
            _ => None,
        })
        .collect();
    assert_eq!(progress, vec![(8, 16), (16, 16)]);
    assert_eq!(
        events.last(),
        Some(&PrinterEvent::JobFinished(JobOutcome::Completed))
    );

    let writes = state.lock().unwrap().writes.clone();
    assert_eq!(writes[0], STATUS_QUERY);
    assert_eq!(writes[1], density(25));
    assert_eq!(writes[2], INIT);
    assert_eq!(writes[3], raster_header(2, 16));
    assert_eq!(writes.len(), 21);
    assert!(writes[4..20]
        .iter()
        .all(|chunk| chunk.len() <= opts.chunk_bytes));
    let expected = cprint_printer::build_job(&image, &opts).unwrap();
    assert_eq!(writes[1..].concat(), expected);
    assert_eq!(writes[20], feed(3));
    assert!(!service.is_cancelled());
}

#[test]
fn cancellation_between_chunks_feeds_two_lines_and_skips_the_rest() {
    let state = Arc::new(Mutex::new(MockState::new()));
    let (notify_tx, notify_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let gate = Gate {
        // 1: auto status, 2: density, 3: init, 4: header, 5: first data chunk.
        at_write: 5,
        notify: notify_tx,
        release: Arc::new(Mutex::new(release_rx)),
    };
    let service = service_with(&state, Some(gate));
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    service.send(PrinterCommand::Print {
        raster: raster(16),
        opts: options(),
    });

    notify_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    service.cancel();
    assert!(service.is_cancelled());
    release_tx.send(()).unwrap();
    let events = wait_for_finished(&service);

    assert_eq!(
        events.last(),
        Some(&PrinterEvent::JobFinished(JobOutcome::Cancelled))
    );
    assert!(events.contains(&PrinterEvent::State(PrinterState::Disconnected)));
    assert!(!events
        .iter()
        .any(|e| matches!(e, PrinterEvent::Progress { .. })));
    let writes = state.lock().unwrap().writes.clone();
    assert_eq!(writes.len(), 6, "only the first raster chunk may be sent");
    assert_eq!(writes[5], feed(2));
    assert!(!state.lock().unwrap().connected);
}

#[test]
fn write_failure_finishes_the_job_without_reconnect() {
    let state = Arc::new(Mutex::new(MockState::new()));
    state.lock().unwrap().fail_write_at = Some(5);
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    service.send(PrinterCommand::Print {
        raster: raster(16),
        opts: options(),
    });
    let events = wait_for_finished(&service);

    let outcome = events.last().unwrap();
    match outcome {
        PrinterEvent::JobFinished(JobOutcome::Failed(message)) => {
            assert!(message.contains("RFCOMM"), "unexpected error: {message}")
        }
        other => panic!("expected a failed job, got {other:?}"),
    }
    assert!(events.contains(&PrinterEvent::State(PrinterState::Error)));
    assert!(!events
        .iter()
        .any(|e| matches!(e, PrinterEvent::JobFinished(JobOutcome::Completed))));
    let snapshot = state.lock().unwrap();
    assert_eq!(snapshot.connect_calls, 1, "no automatic reconnect mid-job");
    assert_eq!(
        snapshot.writes.len(),
        4,
        "no feed or leftover rows after failure"
    );
}

#[test]
fn connect_failure_reports_error_state() {
    let state = Arc::new(Mutex::new(MockState::new()));
    state.lock().unwrap().connect_fails = true;
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    let events = collect_until(&service, |event| {
        matches!(
            event,
            PrinterEvent::State(PrinterState::Error)
                | PrinterEvent::State(PrinterState::Disconnected)
        )
    });
    assert_eq!(events[0], PrinterEvent::State(PrinterState::Connecting));
    assert!(matches!(events[1], PrinterEvent::Error { .. }));
    assert_eq!(events[2], PrinterEvent::State(PrinterState::Error));
    assert!(!events
        .iter()
        .any(|e| matches!(e, PrinterEvent::State(PrinterState::Ready))));
    assert_eq!(state.lock().unwrap().connect_calls, 1);
}

#[test]
fn print_is_rejected_before_connect_and_invalid_raster_is_not_sent() {
    let state = Arc::new(Mutex::new(MockState::new()));
    let service = service_with(&state, None);
    service.send(PrinterCommand::Print {
        raster: raster(2),
        opts: options(),
    });
    let events = collect_until(&service, |event| {
        matches!(event, PrinterEvent::Error { .. })
    });
    assert!(matches!(events[0], PrinterEvent::Error { .. }));
    assert!(state.lock().unwrap().writes.is_empty());

    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    let mut bad_opts = options();
    bad_opts.width_dots = 24;
    service.send(PrinterCommand::Print {
        raster: raster(2),
        opts: bad_opts,
    });
    let events = collect_until(&service, |event| {
        matches!(
            event,
            PrinterEvent::Error {
                detail: Some(_),
                ..
            }
        )
    });
    assert!(events.iter().any(|event| matches!(
        event,
        PrinterEvent::Error { detail: Some(detail), .. } if detail.contains("ширина")
    )));
    let writes = state.lock().unwrap().writes.clone();
    assert_eq!(writes.len(), 1, "only the auto status query was written");
    assert_eq!(writes[0], STATUS_QUERY);
}

#[test]
fn cancel_flag_is_observable_and_resets_on_connect() {
    let state = Arc::new(Mutex::new(MockState::new()));
    let service = service_with(&state, None);
    assert!(!service.is_cancelled());
    service.cancel();
    assert!(service.is_cancelled());
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    let events = collect_until(&service, |event| matches!(event, PrinterEvent::Status(_)));
    assert!(events
        .iter()
        .any(|e| matches!(e, PrinterEvent::State(PrinterState::Ready))));
    assert!(
        !service.is_cancelled(),
        "a fresh connection clears the cancel flag"
    );
}

#[test]
fn atomic_cancel_flag_can_be_set_concurrently() {
    let flag = Arc::new(AtomicBool::new(false));
    let worker = flag.clone();
    let handle = std::thread::spawn(move || worker.store(true, Ordering::SeqCst));
    handle.join().unwrap();
    assert!(flag.load(Ordering::SeqCst));
}

#[test]
fn job_can_keep_the_connection() {
    let state = Arc::new(Mutex::new(MockState::new()));
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    let mut opts = options();
    opts.disconnect_after = false;
    service.send(PrinterCommand::Print {
        raster: raster(4),
        opts,
    });
    let events = wait_for_finished(&service);
    assert_eq!(
        events.last(),
        Some(&PrinterEvent::JobFinished(JobOutcome::Completed))
    );
    assert!(state.lock().unwrap().connected, "connection stays open");
    assert!(events.contains(&PrinterEvent::State(PrinterState::Ready)));
}

#[test]
fn a_silent_printer_is_not_reported_as_a_malformed_status() {
    let state = Arc::new(Mutex::new(MockState::new()));
    state.lock().unwrap().responses.clear();
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    collect_until(&service, |event| {
        matches!(event, PrinterEvent::State(PrinterState::Ready))
    });

    // An explicit status refresh with no reply must stay silent: a paper-out
    // E19A stops answering instead of sending garbage.
    service.send(PrinterCommand::QueryStatus);
    let deadline = Instant::now() + Duration::from_secs(2);
    while state.lock().unwrap().writes.len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut extra = Vec::new();
    while let Some(event) = service.recv_timeout(Duration::from_millis(150)) {
        extra.push(event);
    }
    assert!(
        !extra
            .iter()
            .any(|event| matches!(event, PrinterEvent::Error { .. })),
        "silence must not produce 'некорректный статус': {extra:?}"
    );

    // The error-status query still reports the silence explicitly, so the UI
    // can distinguish "no answer" from "no error".
    service.send(PrinterCommand::QueryError);
    let events = collect_until(&service, |event| {
        matches!(event, PrinterEvent::DeviceError { .. })
    });
    assert!(events.contains(&PrinterEvent::DeviceError {
        code: None,
        replied: false,
    }));
}

#[test]
fn error_query_decodes_the_raw_fault_byte() {
    // Measured E19A reply with the cover open: `err:` 0x02 `.`.
    let state = Arc::new(Mutex::new(MockState::new()));
    state.lock().unwrap().responses = VecDeque::from(vec![b"err:\x02.\x00".to_vec()]);
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    collect_until(&service, |event| {
        matches!(event, PrinterEvent::State(PrinterState::Ready))
    });
    service.send(PrinterCommand::QueryError);
    let events = collect_until(&service, |event| {
        matches!(event, PrinterEvent::DeviceError { .. })
    });
    assert!(events.contains(&PrinterEvent::DeviceError {
        code: Some(0x02),
        replied: true,
    }));
}

#[test]
fn an_unparsable_status_reply_is_logged_not_toasted() {
    let state = Arc::new(Mutex::new(MockState::new()));
    // The E19A sometimes answers the status query with a frame this parser
    // does not understand; that must not raise a repeating user-facing error.
    state.lock().unwrap().responses = VecDeque::from(vec![b"\x00\xFFgarbage".to_vec()]);
    let service = service_with(&state, None);
    service.send(PrinterCommand::Connect {
        mac: "26:00:01:01:E1:9A".into(),
        channel: 2,
    });
    collect_until(&service, |event| {
        matches!(event, PrinterEvent::State(PrinterState::Ready))
    });
    service.send(PrinterCommand::QueryStatus);
    let deadline = Instant::now() + Duration::from_secs(2);
    while state.lock().unwrap().writes.len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut extra = Vec::new();
    while let Some(event) = service.recv_timeout(Duration::from_millis(150)) {
        extra.push(event);
    }
    assert!(
        !extra
            .iter()
            .any(|event| matches!(event, PrinterEvent::Error { .. })),
        "unparsable status must not be a toast: {extra:?}"
    );
}
