//! Нативный замер сетевой задержки (TCP ping) и базовые сведения о среде на Rust.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// Открывает и сразу закрывает TCP-соединение для замера задержки (без передачи каких-либо данных).
pub fn tcp_ping_ms(host: &str, port: u16, timeout_ms: u64) -> Option<f64> {
    let timeout = Duration::from_millis(timeout_ms.clamp(100, 10_000));
    let addr_str = format!("{}:{}", host, port);
    let addr: SocketAddr = if let Ok(sa) = addr_str.parse() {
        sa
    } else {
        addr_str.to_socket_addrs().ok()?.next()?
    };

    let t0 = Instant::now();
    if TcpStream::connect_timeout(&addr, timeout).is_ok() {
        Some(t0.elapsed().as_secs_f64() * 1000.0)
    } else {
        None
    }
}

pub fn cpu_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}
