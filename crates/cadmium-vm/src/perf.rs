//! Performance measurement: monotonic clock plus named stopwatches with aggregate stats.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimerStat {
    pub count: u64,
    pub total_ns: u64,
    pub min_ns: u64,
    pub max_ns: u64,
}

impl TimerStat {
    pub fn mean_ns(&self) -> u64 {
        if self.count == 0 {
            0
        } else {
            self.total_ns / self.count
        }
    }
}

#[derive(Default)]
struct State {
    running: BTreeMap<String, Instant>,
    stats: BTreeMap<String, TimerStat>,
}

pub struct Perf {
    epoch: Instant,
    state: Mutex<State>,
}

impl Default for Perf {
    fn default() -> Self {
        Perf::new()
    }
}

impl Perf {
    pub fn new() -> Perf {
        Perf { epoch: Instant::now(), state: Mutex::new(State::default()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nanoseconds since this `Perf` (i.e. the runtime) was created; monotonic.
    pub fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    /// Starts (or restarts) the stopwatch `label`.
    pub fn start(&self, label: &str) {
        self.lock().running.insert(label.to_string(), Instant::now());
    }

    /// Stops `label`, records the lap, and returns its duration in ns.
    pub fn stop(&self, label: &str) -> Result<u64, String> {
        let mut s = self.lock();
        let began = s.running.remove(label).ok_or_else(|| format!("timer `{label}` was not started"))?;
        let ns = began.elapsed().as_nanos() as u64;
        let st = s.stats.entry(label.to_string()).or_default();
        st.min_ns = if st.count == 0 { ns } else { st.min_ns.min(ns) };
        st.max_ns = st.max_ns.max(ns);
        st.count += 1;
        st.total_ns = st.total_ns.saturating_add(ns);
        Ok(ns)
    }

    pub fn stat(&self, label: &str) -> Option<TimerStat> {
        self.lock().stats.get(label).copied()
    }

    pub fn reset(&self) {
        let mut s = self.lock();
        s.running.clear();
        s.stats.clear();
    }

    pub fn report(&self) -> String {
        let s = self.lock();
        if s.stats.is_empty() {
            return "(no timers recorded)".into();
        }
        let w = s.stats.keys().map(|k| k.len()).max().unwrap_or(5).max(5);
        let mut out = format!("{:<w$}  {:>8}  {:>12}  {:>12}  {:>12}  {:>12}\n", "timer", "count", "total", "mean", "min", "max", w = w);
        for (k, v) in &s.stats {
            out.push_str(&format!(
                "{:<w$}  {:>8}  {:>12}  {:>12}  {:>12}  {:>12}\n",
                k,
                v.count,
                fmt_ns(v.total_ns),
                fmt_ns(v.mean_ns()),
                fmt_ns(v.min_ns),
                fmt_ns(v.max_ns),
                w = w
            ));
        }
        out.trim_end().to_string()
    }
}

pub fn fmt_ns(ns: u64) -> String {
    if ns >= 1_000_000_000 {
        format!("{:.3}s", ns as f64 / 1e9)
    } else if ns >= 1_000_000 {
        format!("{:.3}ms", ns as f64 / 1e6)
    } else if ns >= 1_000 {
        format!("{:.3}us", ns as f64 / 1e3)
    } else {
        format!("{ns}ns")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn clock_is_monotonic() {
        let p = Perf::new();
        let a = p.now_ns();
        std::thread::sleep(Duration::from_millis(2));
        assert!(p.now_ns() > a);
    }

    #[test]
    fn stopwatch_records_laps() {
        let p = Perf::new();
        p.start("x");
        std::thread::sleep(Duration::from_millis(3));
        let ns = p.stop("x").unwrap();
        assert!(ns >= 3_000_000);
        p.start("x");
        p.stop("x").unwrap();
        let st = p.stat("x").unwrap();
        assert_eq!(st.count, 2);
        assert!(st.min_ns <= st.max_ns && st.total_ns >= st.max_ns);
    }

    #[test]
    fn stop_without_start_errors_and_reset_clears() {
        let p = Perf::new();
        assert!(p.stop("nope").is_err());
        p.start("a");
        p.stop("a").unwrap();
        p.reset();
        assert!(p.stat("a").is_none());
        assert_eq!(p.report(), "(no timers recorded)");
    }

    #[test]
    fn report_lists_timers_and_formats_units() {
        let p = Perf::new();
        p.start("alpha");
        p.stop("alpha").unwrap();
        assert!(p.report().contains("alpha"));
        assert_eq!(fmt_ns(999), "999ns");
        assert_eq!(fmt_ns(1_500), "1.500us");
        assert_eq!(fmt_ns(2_000_000), "2.000ms");
        assert_eq!(fmt_ns(3_000_000_000), "3.000s");
    }
}
