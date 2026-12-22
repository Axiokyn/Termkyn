//! The program's clock.

use std::sync::OnceLock;
use std::time::Instant;

/// Seconds since startup.
pub fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}
