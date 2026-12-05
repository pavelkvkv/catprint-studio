//! Print transport abstraction, RFCOMM implementation and device discovery.
//!
//! Only the raw-socket implementation is Linux-specific; discovery parsing,
//! retry logic and the trait itself are available on every target so tests
//! can exercise them without Bluetooth hardware.

use std::collections::HashMap;
use std::io;
use std::process::Command;
use std::time::Duration;

use crate::error::TransportError;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
pub const QUERY_TIMEOUT: Duration = Duration::from_millis(400);
pub const CONNECT_RETRIES: u32 = 8;
pub const CONNECT_RETRY_DELAY: Duration = Duration::from_millis(1500);

/// Minimal byte pipe to the printer. Implementations must not block forever.
pub trait Transport: Send {
    fn connect(&mut self) -> Result<(), TransportError>;
    fn write_all(&mut self, data: &[u8]) -> Result<(), TransportError>;
    fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize, TransportError>;
    fn disconnect(&mut self);
    fn is_connected(&self) -> bool;
}

/// Retry transient connection attempts without any hardware dependency.
///
/// A just-woken printer often answers `EHOSTDOWN` for a few seconds, so
/// EBUSY/EAGAIN/EHOSTDOWN/EHOSTUNREACH/ENETUNREACH/ETIMEDOUT are retried;
/// other errors fail immediately. `sleep` is injected so tests use zero delay.
pub fn retry_connect<T, F, S>(
    mut attempt: F,
    mut sleep: S,
    max_attempts: u32,
    delay: Duration,
) -> Result<T, TransportError>
where
    F: FnMut() -> Result<T, TransportError>,
    S: FnMut(Duration),
{
    let mut last_error = None;
    for index in 0..max_attempts.max(1) {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(err) => {
                let retryable = err.is_transient() && index + 1 < max_attempts.max(1);
                if retryable {
                    tracing::debug!(
                        attempt = index + 1,
                        max = max_attempts,
                        error = %err,
                        "повтор подключения к принтеру"
                    );
                }
                last_error = Some(err);
                if !retryable {
                    break;
                }
                sleep(delay);
            }
        }
    }
    Err(last_error
        .unwrap_or_else(|| TransportError::Connect("не осталось попыток подключения".to_owned())))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDevice {
    pub mac: String,
    pub name: String,
}

/// Parse `bluetoothctl` output: strip ANSI colour codes, collect
/// `[NEW] Device MAC NAME` lines, deduplicate by MAC and sort by name.
pub fn parse_scan_output(data: &[u8]) -> Vec<DiscoveredDevice> {
    let clean = strip_ansi(data);
    let text = String::from_utf8_lossy(&clean);
    let marker = "[NEW] Device ";
    let mut devices: HashMap<String, String> = HashMap::new();

    for line in text.lines() {
        let Some(position) = find_ignore_ascii_case(line, marker) else {
            continue;
        };
        let rest = &line[position + marker.len()..];
        let mut parts = rest.split_whitespace();
        let Some(mac) = parts.next() else { continue };
        if !is_mac(mac) {
            continue;
        }
        let name_offset = rest.find(mac).unwrap_or(0) + mac.len();
        let name = rest[name_offset..].trim();
        if name.is_empty() {
            continue;
        }
        devices
            .entry(mac.to_ascii_uppercase())
            .or_insert_with(|| name.to_owned());
    }

    let mut result: Vec<DiscoveredDevice> = devices
        .into_iter()
        .map(|(mac, name)| DiscoveredDevice { mac, name })
        .collect();
    result.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.mac.cmp(&b.mac)));
    result
}

/// Run `bluetoothctl --timeout N scan on`; any failure means "no devices".
#[cfg(target_os = "linux")]
pub fn scan_devices(timeout: Duration) -> Vec<DiscoveredDevice> {
    let seconds = timeout.as_secs().clamp(1, 300).to_string();
    let output = match Command::new("bluetoothctl")
        .args(["--timeout", &seconds, "scan", "on"])
        .output()
    {
        Ok(output) => output,
        Err(err) => {
            tracing::warn!(error = %err, "не удалось запустить bluetoothctl");
            return Vec::new();
        }
    };
    if !output.status.success() {
        tracing::warn!(status = %output.status, "сканирование Bluetooth завершилось ошибкой");
    }
    parse_scan_output(&output.stdout)
}

/// Non-Linux builds keep the same API but cannot discover classic devices.
#[cfg(not(target_os = "linux"))]
pub fn scan_devices(_timeout: Duration) -> Vec<DiscoveredDevice> {
    Vec::new()
}

fn strip_ansi(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut index = 0;
    while index < data.len() {
        if data[index] == 0x1B && index + 1 < data.len() && data[index + 1] == b'[' {
            index += 2;
            while index < data.len() && !(0x40..=0x7E).contains(&data[index]) {
                index += 1;
            }
            if index < data.len() {
                index += 1;
            }
            continue;
        }
        out.push(data[index]);
        index += 1;
    }
    out
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    let haystack = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .find(|&i| haystack[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

fn is_mac(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 17
        && [2, 5, 8, 11, 14].iter().all(|&i| bytes[i] == b':')
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| [2, 5, 8, 11, 14].contains(&i) || b.is_ascii_hexdigit())
}

#[cfg(target_os = "linux")]
mod rfcomm {
    use super::*;

    const AF_BLUETOOTH: libc::c_int = 31;
    const BTPROTO_RFCOMM: libc::c_int = 3;

    /// Mirrors `struct sockaddr_rc` from `<bluetooth/bluetooth.h>`.
    #[repr(C)]
    struct SockaddrRc {
        rc_family: libc::sa_family_t,
        /// Linux `bdaddr_t` stores the printed MAC in reverse byte order.
        rc_bdaddr: [u8; 6],
        rc_channel: u8,
    }

    /// Classic SPP socket. No privileges and no bluetoothd changes required.
    pub struct RfcommTransport {
        mac: String,
        channel: u8,
        timeout: Duration,
        connect_timeout: Duration,
        write_timeout: Duration,
        fd: Option<libc::c_int>,
    }

    impl RfcommTransport {
        pub fn new(mac: impl Into<String>, channel: u8, timeout: Duration) -> Self {
            Self {
                mac: mac.into(),
                channel,
                timeout,
                connect_timeout: timeout,
                write_timeout: timeout,
                fd: None,
            }
        }

        /// Per-profile timeouts (spec §7.1).
        pub fn with_timeouts(
            mac: impl Into<String>,
            channel: u8,
            connect_timeout: Duration,
            write_timeout: Duration,
        ) -> Self {
            Self {
                mac: mac.into(),
                channel,
                timeout: write_timeout,
                connect_timeout,
                write_timeout,
                fd: None,
            }
        }

        pub fn mac(&self) -> &str {
            &self.mac
        }

        pub fn channel(&self) -> u8 {
            self.channel
        }

        fn open_once(&self) -> Result<libc::c_int, TransportError> {
            let fd = unsafe { libc::socket(AF_BLUETOOTH, libc::SOCK_STREAM, BTPROTO_RFCOMM) };
            if fd < 0 {
                return Err(TransportError::Io(io::Error::last_os_error()));
            }
            let result = self.configure_and_connect(fd);
            if result.is_err() {
                unsafe { libc::close(fd) };
            }
            result
        }

        fn configure_and_connect(&self, fd: libc::c_int) -> Result<libc::c_int, TransportError> {
            set_socket_timeout(fd, libc::SO_SNDTIMEO, self.write_timeout)?;
            set_socket_timeout(fd, libc::SO_RCVTIMEO, self.connect_timeout)?;

            let mut address: SockaddrRc = unsafe { std::mem::zeroed() };
            address.rc_family = AF_BLUETOOTH as libc::sa_family_t;
            address.rc_bdaddr = parse_bdaddr(&self.mac)?;
            address.rc_channel = self.channel;

            let status = unsafe {
                libc::connect(
                    fd,
                    &address as *const SockaddrRc as *const libc::sockaddr,
                    std::mem::size_of::<SockaddrRc>() as libc::socklen_t,
                )
            };
            if status < 0 {
                return Err(TransportError::Io(io::Error::last_os_error()));
            }
            set_socket_timeout(fd, libc::SO_RCVTIMEO, self.timeout)?;
            Ok(fd)
        }
    }

    impl Transport for RfcommTransport {
        fn connect(&mut self) -> Result<(), TransportError> {
            if self.fd.is_some() {
                return Ok(());
            }
            let fd = retry_connect(
                || self.open_once(),
                |_| std::thread::sleep(CONNECT_RETRY_DELAY),
                CONNECT_RETRIES,
                CONNECT_RETRY_DELAY,
            )?;
            self.fd = Some(fd);
            Ok(())
        }

        fn write_all(&mut self, data: &[u8]) -> Result<(), TransportError> {
            let fd = self.fd.ok_or(TransportError::NotConnected)?;
            let mut sent = 0;
            while sent < data.len() {
                let result = unsafe {
                    libc::send(
                        fd,
                        data[sent..].as_ptr() as *const libc::c_void,
                        data.len() - sent,
                        libc::MSG_NOSIGNAL,
                    )
                };
                if result < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    if err.kind() == io::ErrorKind::WouldBlock {
                        return Err(TransportError::TimedOut);
                    }
                    return Err(TransportError::Io(err));
                }
                if result == 0 {
                    return Err(TransportError::NotConnected);
                }
                sent += result as usize;
            }
            Ok(())
        }

        fn read_timeout(
            &mut self,
            buf: &mut [u8],
            timeout: Duration,
        ) -> Result<usize, TransportError> {
            let fd = self.fd.ok_or(TransportError::NotConnected)?;
            set_socket_timeout(fd, libc::SO_RCVTIMEO, timeout)?;
            loop {
                let result =
                    unsafe { libc::recv(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len(), 0) };
                if result < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    if err.kind() == io::ErrorKind::WouldBlock {
                        return Ok(0);
                    }
                    return Err(TransportError::Io(err));
                }
                return Ok(result as usize);
            }
        }

        fn disconnect(&mut self) {
            if let Some(fd) = self.fd.take() {
                unsafe { libc::close(fd) };
            }
        }

        fn is_connected(&self) -> bool {
            self.fd.is_some()
        }
    }

    impl Drop for RfcommTransport {
        fn drop(&mut self) {
            self.disconnect();
        }
    }

    fn parse_bdaddr(mac: &str) -> Result<[u8; 6], TransportError> {
        let parts: Vec<&str> = mac.split(':').collect();
        if parts.len() != 6 {
            return Err(TransportError::Connect(format!(
                "некорректный MAC-адрес принтера: {mac}"
            )));
        }
        let mut address = [0u8; 6];
        for (index, part) in parts.iter().enumerate() {
            if part.len() != 2 {
                return Err(TransportError::Connect(format!(
                    "некорректный MAC-адрес принтера: {mac}"
                )));
            }
            let byte = u8::from_str_radix(part, 16).map_err(|_| {
                TransportError::Connect(format!("некорректный MAC-адрес принтера: {mac}"))
            })?;
            address[5 - index] = byte;
        }
        Ok(address)
    }

    fn set_socket_timeout(
        fd: libc::c_int,
        option: libc::c_int,
        timeout: Duration,
    ) -> Result<(), TransportError> {
        let value = libc::timeval {
            tv_sec: timeout.as_secs() as libc::time_t,
            tv_usec: timeout.subsec_micros() as libc::suseconds_t,
        };
        let status = unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                option,
                &value as *const libc::timeval as *const libc::c_void,
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        if status < 0 {
            Err(TransportError::Io(io::Error::last_os_error()))
        } else {
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn mac_is_stored_in_kernel_byte_order() {
            assert_eq!(
                parse_bdaddr("26:00:01:01:E1:9A").unwrap(),
                [0x9A, 0xE1, 0x01, 0x01, 0x00, 0x26]
            );
            assert!(parse_bdaddr("not-a-mac").is_err());
            assert!(parse_bdaddr("26:00:01:01:E1:GG").is_err());
        }

        #[test]
        fn rfcomm_transport_reports_connection_state() {
            let mut transport = RfcommTransport::new("26:00:01:01:E1:9A", 2, QUERY_TIMEOUT);
            assert_eq!(transport.mac(), "26:00:01:01:E1:9A");
            assert_eq!(transport.channel(), 2);
            assert!(!transport.is_connected());
            assert!(matches!(
                transport.write_all(&[1]),
                Err(TransportError::NotConnected)
            ));
            assert!(matches!(
                transport.read_timeout(&mut [0; 4], QUERY_TIMEOUT),
                Err(TransportError::NotConnected)
            ));
            transport.disconnect();
        }
    }
}

#[cfg(target_os = "linux")]
pub use rfcomm::RfcommTransport;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn busy() -> TransportError {
        TransportError::Io(io::Error::from_raw_os_error(16))
    }

    #[test]
    fn retry_connect_retries_only_busy_errors() {
        let sleeps: Arc<Mutex<Vec<Duration>>> = Arc::new(Mutex::new(Vec::new()));
        let attempts = Arc::new(Mutex::new(0));
        let observed_sleeps = sleeps.clone();
        let observed_attempts = attempts.clone();

        let result = retry_connect(
            || {
                *observed_attempts.lock().unwrap() += 1;
                if *observed_attempts.lock().unwrap() < 3 {
                    Err(busy())
                } else {
                    Ok(42)
                }
            },
            |delay| observed_sleeps.lock().unwrap().push(delay),
            8,
            Duration::ZERO,
        );
        assert_eq!(result.unwrap(), 42);
        assert_eq!(*attempts.lock().unwrap(), 3);
        assert_eq!(*sleeps.lock().unwrap(), vec![Duration::ZERO; 2]);

        let mut count = 0;
        let failure: Result<(), TransportError> = retry_connect(
            || {
                count += 1;
                Err(busy())
            },
            |_| {},
            8,
            Duration::ZERO,
        );
        assert!(failure.is_err());
        assert_eq!(count, 8);

        let mut count = 0;
        let failure: Result<(), TransportError> = retry_connect(
            || {
                count += 1;
                Err(TransportError::NotConnected)
            },
            |_| {},
            8,
            Duration::ZERO,
        );
        assert!(matches!(failure, Err(TransportError::NotConnected)));
        assert_eq!(count, 1);
    }

    #[test]
    fn retry_connect_retries_a_waking_printer() {
        let mut count = 0;
        let result = retry_connect(
            || {
                count += 1;
                if count < 3 {
                    Err(TransportError::Io(io::Error::from_raw_os_error(112)))
                } else {
                    Ok(7)
                }
            },
            |_| {},
            8,
            Duration::ZERO,
        );
        assert_eq!(result.unwrap(), 7);
        assert_eq!(count, 3);
    }

    #[test]
    fn scan_parser_strips_ansi_and_deduplicates() {
        let fixture = concat!(
            "\x1b[1;31m[NEW] Device 26:00:01:01:E1:9A YHK-E19A\x1b[0m\n",
            "some unrelated line\n",
            "[NEW] Device 11:22:33:44:55:66 Zebra\n",
            "[NEW] Device 26:00:01:01:E1:9A YHK-E19A\n",
            "[NEW] Device AA:BB:CC:DD:EE:FF Alpha\n",
            "[NEW] Device short-name Bad\n",
            "[NEW] Device GG:BB:CC:DD:EE:FF BadMac\n",
        );
        assert_eq!(
            parse_scan_output(fixture.as_bytes()),
            vec![
                DiscoveredDevice {
                    mac: "AA:BB:CC:DD:EE:FF".into(),
                    name: "Alpha".into()
                },
                DiscoveredDevice {
                    mac: "26:00:01:01:E1:9A".into(),
                    name: "YHK-E19A".into()
                },
                DiscoveredDevice {
                    mac: "11:22:33:44:55:66".into(),
                    name: "Zebra".into()
                },
            ]
        );
        assert!(parse_scan_output(b"no devices here").is_empty());
    }

    #[test]
    fn mac_filter_accepts_only_seventeen_character_addresses() {
        assert!(is_mac("26:00:01:01:E1:9A"));
        assert!(!is_mac("26:00:01:01:E1:9"));
        assert!(!is_mac("26-00-01-01-E1-9A"));
        assert!(!is_mac("26:00:01:01:E1:9Z"));
    }
}
