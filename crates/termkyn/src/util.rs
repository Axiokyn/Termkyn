//! El reloj del programa.

use std::sync::OnceLock;
use std::time::Instant;

/// Segundos desde que arrancó.
pub fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}
