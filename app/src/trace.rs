//! Start-up marks for measuring (`EWE_APPS_TRACE=1`): one JSON line per mark
//! on stderr with the milliseconds since the process started — ewe-apps'
//! `scripts/perf.sh` and ewe Settings' `scripts/measure.sh` read them.

use std::sync::OnceLock;
use std::time::Instant;

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Note `what` (`main`, `init`, `window`, `painted`, `body`) when tracing is on.
pub fn mark(what: &str) {
    let t0 = start();
    if std::env::var_os("EWE_APPS_TRACE").is_some() {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("{{\"mark\":\"{what}\",\"ms\":{ms:.1}}}");
    }
}
