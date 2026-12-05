//! Read-only printer probe: status, serial, product, temperature, error.
//! Usage: cargo run -p cprint-printer --example status -- [MAC]
use std::time::Duration;

use cprint_printer::proto::{
    parse_error, parse_product, parse_serial, parse_status, parse_temperature, ERROR_QUERY,
    PRODUCT_QUERY, SERIAL_QUERY, STATUS_QUERY, TEMP_QUERY,
};
use cprint_printer::{RfcommTransport, Transport};

fn query(t: &mut RfcommTransport, cmd: &[u8]) -> Vec<u8> {
    if let Err(e) = t.write_all(cmd) {
        eprintln!("write error: {e}");
        return Vec::new();
    }
    let mut buf = [0u8; 512];
    match t.read_timeout(&mut buf, Duration::from_millis(600)) {
        Ok(n) => buf[..n].to_vec(),
        Err(e) => {
            eprintln!("read error: {e}");
            Vec::new()
        }
    }
}

fn main() {
    let mac = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "26:00:01:01:E1:9A".to_string());
    let mut t = RfcommTransport::with_timeouts(
        &mac,
        2,
        Duration::from_millis(10_000),
        Duration::from_millis(5_000),
    );
    println!("connecting to {mac} ch2 ...");
    if let Err(e) = t.connect() {
        eprintln!("connect failed: {e}");
        std::process::exit(1);
    }
    println!("connected");
    let s = query(&mut t, &STATUS_QUERY);
    println!("status raw: {:?}", String::from_utf8_lossy(&s));
    println!("status parsed: {:?}", parse_status(&s));
    let s = query(&mut t, &SERIAL_QUERY);
    println!("serial: {:?}", parse_serial(&s));
    let p = query(&mut t, &PRODUCT_QUERY);
    println!("product: {:?}", parse_product(&p));
    let tmp = query(&mut t, &TEMP_QUERY);
    println!(
        "temp raw: {:?} parsed: {:?}",
        String::from_utf8_lossy(&tmp),
        parse_temperature(&tmp)
    );
    let err = query(&mut t, &ERROR_QUERY);
    println!(
        "error raw: {:?} parsed: {:?}",
        String::from_utf8_lossy(&err),
        parse_error(&err)
    );
    t.disconnect();
    println!("disconnected");
}
