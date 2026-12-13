//! Background printer service: one worker owns the transport and translates
//! UI commands into byte streams and events.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cprint_doc::PackedRaster;
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};

use crate::error::TransportError;
use crate::proto::{
    build_job, feed, parse_error, parse_product, parse_serial, parse_status, parse_temperature,
    validate_raster, JobOptions, ERROR_QUERY, PRODUCT_QUERY, SERIAL_QUERY, STATUS_QUERY,
    TEMP_QUERY,
};
use crate::transport::{Transport, QUERY_TIMEOUT};

const PROGRESS_EVERY_CHUNKS: u32 = 8;
const COMMAND_POLL: Duration = Duration::from_millis(10);
const CANCEL_FEED_LINES: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrinterState {
    Disconnected,
    Connecting,
    Ready,
    Printing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrinterEvent {
    State(PrinterState),
    Status(crate::proto::StatusInfo),
    Serial(String),
    Product(String),
    Progress {
        sent_rows: u32,
        total_rows: u32,
    },
    JobFinished(JobOutcome),
    Temperature(f32),
    /// Reply to the error-status query. `code` is the raw fault byte
    /// (`Some(0)` means "no fault"); `replied == false` means the printer
    /// stayed silent (timeout), which is distinct from an explicit answer.
    DeviceError {
        code: Option<u8>,
        replied: bool,
    },
    Error {
        message: String,
        detail: Option<String>,
    },
    Info(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrinterCommand {
    Connect {
        mac: String,
        channel: u8,
    },
    Disconnect,
    QueryStatus,
    QuerySerial,
    QueryProduct,
    QueryTemperature,
    QueryError,
    Print {
        raster: PackedRaster,
        opts: JobOptions,
    },
    Feed(u32),
    Shutdown,
}

#[derive(Debug, Clone, Copy)]
enum Query {
    Status,
    Serial,
    Product,
    Temperature,
    ErrorStatus,
}

/// Handle of the printer worker. Cloning is deliberately not supported: the
/// worker is joined by `Drop` when the last handle goes away.
pub struct PrinterService {
    commands: Sender<PrinterCommand>,
    events: Receiver<PrinterEvent>,
    cancelled: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl PrinterService {
    /// Start the worker; `factory` creates a fresh transport for every connect.
    pub fn spawn<F>(factory: F) -> Self
    where
        F: Fn(&str, u8) -> Box<dyn Transport> + Send + 'static,
    {
        let (command_tx, command_rx) = unbounded();
        let (event_tx, event_rx) = unbounded();
        let cancelled = Arc::new(AtomicBool::new(false));

        let worker_state = Worker {
            transport: None,
            factory: Box::new(factory),
            commands: command_rx,
            events: event_tx.clone(),
            cancelled: Arc::clone(&cancelled),
            state: PrinterState::Disconnected,
        };

        let worker = match thread::Builder::new()
            .name("cprint-printer".to_owned())
            .spawn(move || worker_state.run())
        {
            Ok(handle) => Some(handle),
            Err(err) => {
                let _ = event_tx.send(PrinterEvent::Error {
                    message: "Не удалось запустить поток принтера".to_owned(),
                    detail: Some(err.to_string()),
                });
                None
            }
        };

        Self {
            commands: command_tx,
            events: event_rx,
            cancelled,
            worker,
        }
    }

    pub fn send(&self, command: PrinterCommand) {
        let _ = self.commands.send(command);
    }

    /// Request cancellation; the worker stops between raster chunks.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn try_recv(&self) -> Option<PrinterEvent> {
        self.events.try_recv().ok()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<PrinterEvent> {
        self.events.recv_timeout(timeout).ok()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

impl Drop for PrinterService {
    fn drop(&mut self) {
        // Abort a running job between chunks before joining the worker.
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = self.commands.send(PrinterCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

type TransportFactory = Box<dyn Fn(&str, u8) -> Box<dyn Transport> + Send>;

struct Worker {
    transport: Option<Box<dyn Transport>>,
    factory: TransportFactory,
    commands: Receiver<PrinterCommand>,
    events: Sender<PrinterEvent>,
    cancelled: Arc<AtomicBool>,
    state: PrinterState,
}

impl Worker {
    fn run(mut self) {
        loop {
            match self.commands.recv_timeout(COMMAND_POLL) {
                Ok(PrinterCommand::Shutdown) => break,
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.close_transport();
    }

    fn handle(&mut self, command: PrinterCommand) {
        match command {
            PrinterCommand::Connect { mac, channel } => self.connect(&mac, channel),
            PrinterCommand::Disconnect => self.disconnect(),
            PrinterCommand::QueryStatus => self.query(Query::Status, true),
            // Identity is nice-to-have: the E19A stops answering serial and
            // product queries while the cover is open, and a toast about an
            // unreadable serial number adds nothing the fault state does not.
            PrinterCommand::QuerySerial => self.query(Query::Serial, false),
            PrinterCommand::QueryProduct => self.query(Query::Product, false),
            PrinterCommand::QueryTemperature => self.query(Query::Temperature, false),
            PrinterCommand::QueryError => self.query(Query::ErrorStatus, false),
            PrinterCommand::Print { raster, opts } => self.print(&raster, &opts),
            PrinterCommand::Feed(lines) => self.manual_feed(lines),
            PrinterCommand::Shutdown => {}
        }
    }

    fn emit(&self, event: PrinterEvent) {
        let _ = self.events.send(event);
    }

    fn set_state(&mut self, state: PrinterState) {
        self.state = state;
        self.emit(PrinterEvent::State(state));
    }

    fn close_transport(&mut self) {
        if let Some(mut transport) = self.transport.take() {
            transport.disconnect();
        }
    }

    fn connect(&mut self, mac: &str, channel: u8) {
        if self.state == PrinterState::Printing {
            return;
        }
        self.close_transport();
        self.set_state(PrinterState::Connecting);
        tracing::info!(mac, channel, "подключение к принтеру");

        let mut transport = (self.factory)(mac, channel);
        match transport.connect() {
            Ok(()) => {
                self.transport = Some(transport);
                self.cancelled.store(false, Ordering::SeqCst);
                self.set_state(PrinterState::Ready);
                // Query status immediately after connecting, without treating
                // a silent printer as a failed connection.
                self.query(Query::Status, false);
            }
            Err(err) => {
                self.emit(PrinterEvent::Error {
                    message: "Не удалось подключиться к принтеру".to_owned(),
                    detail: Some(err.to_string()),
                });
                self.set_state(PrinterState::Error);
            }
        }
    }

    fn disconnect(&mut self) {
        self.close_transport();
        self.set_state(PrinterState::Disconnected);
    }

    fn write(&mut self, data: &[u8]) -> Result<(), TransportError> {
        match self.transport.as_mut() {
            Some(transport) => transport.write_all(data),
            None => Err(TransportError::NotConnected),
        }
    }

    fn query(&mut self, kind: Query, report_failure: bool) {
        if self.state == PrinterState::Printing || self.state != PrinterState::Ready {
            return;
        }
        let (request, what) = match kind {
            Query::Status => (&STATUS_QUERY[..], "статус"),
            Query::Serial => (&SERIAL_QUERY[..], "серийный номер"),
            Query::Product => (&PRODUCT_QUERY[..], "идентификатор изделия"),
            Query::Temperature => (&TEMP_QUERY[..], "температуру"),
            Query::ErrorStatus => (&ERROR_QUERY[..], "состояние ошибки"),
        };
        if let Err(err) = self.write(request) {
            if report_failure {
                self.emit(PrinterEvent::Error {
                    message: format!("Не удалось запросить {what} принтера"),
                    detail: Some(err.to_string()),
                });
                self.close_transport();
                self.set_state(PrinterState::Disconnected);
            }
            return;
        }

        let mut buffer = [0u8; 256];
        let count = match self.transport.as_mut() {
            Some(transport) => match transport.read_timeout(&mut buffer, QUERY_TIMEOUT) {
                Ok(count) => count,
                Err(err) => {
                    if report_failure {
                        self.emit(PrinterEvent::Error {
                            message: format!("Не удалось прочитать {what} принтера"),
                            detail: Some(err.to_string()),
                        });
                    }
                    return;
                }
            },
            None => return,
        };
        let reply = &buffer[..count.min(buffer.len())];
        let replied = count > 0;
        let raw: String = reply.iter().map(|byte| format!("{byte:02X}")).collect();
        tracing::debug!(query = what, replied, reply = %raw, "printer query reply");
        let event = match kind {
            Query::Status => parse_status(reply).map(PrinterEvent::Status),
            Query::Serial => parse_serial(reply).map(PrinterEvent::Serial),
            Query::Product => parse_product(reply).map(PrinterEvent::Product),
            Query::Temperature => parse_temperature(reply).map(PrinterEvent::Temperature),
            Query::ErrorStatus => Some(PrinterEvent::DeviceError {
                code: parse_error(reply),
                replied,
            }),
        };
        match event {
            Some(event) => self.emit(event),
            // Status telemetry is optional: the E19A sometimes answers the
            // status query with a non-status frame (or stops answering at
            // all). That must not become a repeating user-facing error; the
            // raw reply is logged above for diagnosis.
            None if matches!(kind, Query::Status) => {
                tracing::debug!(reply = %raw, "status reply could not be parsed");
            }
            None if report_failure => self.emit(PrinterEvent::Error {
                message: format!("Принтер вернул некорректный {what}"),
                detail: None,
            }),
            None => {}
        }
    }

    fn manual_feed(&mut self, lines: u32) {
        if lines > crate::proto::MAX_FEED_LINES {
            self.emit(PrinterEvent::Error {
                message: format!(
                    "слишком большая подача ленты: {lines} строк (максимум {})",
                    crate::proto::MAX_FEED_LINES
                ),
                detail: None,
            });
            return;
        }
        if self.state != PrinterState::Ready {
            self.emit(PrinterEvent::Error {
                message: "Принтер не готов к подаче ленты".to_owned(),
                detail: None,
            });
            return;
        }
        if let Err(err) = self.write(&feed(lines)) {
            self.emit(PrinterEvent::Error {
                message: "Не удалось подать ленту".to_owned(),
                detail: Some(err.to_string()),
            });
            self.close_transport();
            self.set_state(PrinterState::Disconnected);
        }
    }

    fn print(&mut self, raster: &PackedRaster, opts: &JobOptions) {
        if self.state != PrinterState::Ready || self.transport.is_none() {
            self.emit(PrinterEvent::Error {
                message: "Принтер не готов к печати".to_owned(),
                detail: None,
            });
            return;
        }
        if let Err(err) = validate_raster(raster, opts.width_dots) {
            self.emit(PrinterEvent::Error {
                message: "Растр не прошёл проверку перед печатью".to_owned(),
                detail: Some(err.to_string()),
            });
            return;
        }

        self.cancelled.store(false, Ordering::SeqCst);
        let job = match build_job(raster, opts) {
            Ok(job) => job,
            Err(err) => {
                self.emit(PrinterEvent::Error {
                    message: "Растр не прошёл проверку перед печатью".to_owned(),
                    detail: Some(err.to_string()),
                });
                return;
            }
        };

        self.set_state(PrinterState::Printing);
        let started = std::time::Instant::now();

        // Prefix: density, init, raster header. Each is a separate write so a
        // cancelled job can never leave a partial command in the stream.
        for chunk in [&job[..4], &job[4..6], &job[6..14]] {
            if let Err(err) = self.write(chunk) {
                self.fail_job(err);
                return;
            }
            Self::maybe_pause(opts.chunk_pause);
        }

        let row_bytes = raster.width_bytes as usize;
        let rows_per_chunk = (opts.chunk_bytes.max(1) / row_bytes.max(1)).max(1) as u32;
        let total_rows = raster.height_rows as u32;
        let mut sent_rows = 0u32;
        let mut chunks = 0u32;
        let mut last_progress = 0u32;

        while sent_rows < total_rows {
            if self.is_cancelled() {
                self.cancel_job();
                return;
            }
            let rows = rows_per_chunk.min(total_rows - sent_rows);
            let start = 14 + sent_rows as usize * row_bytes;
            let end = start + rows as usize * row_bytes;
            if let Err(err) = self.write(&job[start..end]) {
                self.fail_job(err);
                return;
            }
            sent_rows += rows;
            chunks += 1;
            if chunks.is_multiple_of(PROGRESS_EVERY_CHUNKS) {
                self.emit(PrinterEvent::Progress {
                    sent_rows,
                    total_rows,
                });
                last_progress = sent_rows;
            }
            if sent_rows < total_rows {
                Self::maybe_pause(opts.chunk_pause);
            }
        }

        if self.is_cancelled() {
            self.cancel_job();
            return;
        }
        if last_progress != total_rows {
            self.emit(PrinterEvent::Progress {
                sent_rows,
                total_rows,
            });
        }

        if let Err(err) = self.write(&feed(opts.feed_lines)) {
            self.fail_job(err);
            return;
        }
        tracing::info!(
            rows = total_rows,
            bytes = job.len(),
            elapsed_ms = started.elapsed().as_millis(),
            "печать завершена"
        );
        if opts.disconnect_after {
            self.close_transport();
            self.set_state(PrinterState::Disconnected);
        } else {
            self.set_state(PrinterState::Ready);
        }
        self.emit(PrinterEvent::JobFinished(JobOutcome::Completed));
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn maybe_pause(pause: Duration) {
        if !pause.is_zero() {
            thread::sleep(pause);
        }
    }

    fn cancel_job(&mut self) {
        // Feed twice so the partially printed image leaves the head cleanly.
        if let Some(transport) = self.transport.as_mut() {
            let _ = transport.write_all(&feed(CANCEL_FEED_LINES));
        }
        self.close_transport();
        self.set_state(PrinterState::Disconnected);
        self.emit(PrinterEvent::JobFinished(JobOutcome::Cancelled));
    }

    fn fail_job(&mut self, err: TransportError) {
        tracing::warn!(error = %err, "печать прервана ошибкой записи");
        self.close_transport();
        self.set_state(PrinterState::Error);
        self.emit(PrinterEvent::JobFinished(JobOutcome::Failed(
            err.to_string(),
        )));
    }
}
