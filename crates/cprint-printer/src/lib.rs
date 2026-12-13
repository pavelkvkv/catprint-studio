//! Printer transport, ESC/POS subset and background print-job manager.
//!
//! The only image contract is [`cprint_doc::PackedRaster`]: a 1-bit raster in
//! printer-buffer order. Everything sent to the device is built from that
//! raster without re-rendering it.

pub mod calibration;
pub mod encoder;
mod error;
pub mod proto;
pub mod service;
pub mod transport;

pub use calibration::{resample_rows, FEED_SCALE_MAX, FEED_SCALE_MIN};
pub use encoder::{BwEncoder, EncoderInput, GrayEncoder, OutputEncoder, GRAY_ROW_CMD};
pub use error::{JobError, TransportError};
pub use proto::{
    build_job, parse_error, parse_product, parse_serial, parse_status, parse_temperature,
    validate_raster, JobOptions, StatusInfo, ERROR_QUERY, ERR_COVER_OR_NO_PAPER, INIT,
    PRODUCT_QUERY, SERIAL_QUERY, STATUS_QUERY, TEMP_QUERY,
};
pub use service::{JobOutcome, PrinterCommand, PrinterEvent, PrinterService, PrinterState};
pub use transport::{
    parse_scan_output, retry_connect, scan_devices, DiscoveredDevice, Transport, CONNECT_RETRIES,
    CONNECT_RETRY_DELAY, CONNECT_TIMEOUT, QUERY_TIMEOUT, WRITE_TIMEOUT,
};

#[cfg(target_os = "linux")]
pub use transport::RfcommTransport;
