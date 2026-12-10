use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How the worker bound to a channel is placed on OS threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exec {
    /// One dedicated OS thread per worker.
    Dedicated,
    /// Pooled: lanes are chosen in rotation.
    RoundRobin,
    /// Pooled: lanes are chosen by a lottery weighted towards less-loaded lanes.
    Lottery,
}

impl Exec {
    pub fn parse(s: &str) -> Option<Exec> {
        match s {
            "thread" | "dedicated" => Some(Exec::Dedicated),
            "round_robin" | "roundrobin" | "rr" => Some(Exec::RoundRobin),
            "lottery" => Some(Exec::Lottery),
            _ => None,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Exec::Dedicated => "thread",
            Exec::RoundRobin => "round_robin",
            Exec::Lottery => "lottery",
        }
    }
}

pub type Job = Box<dyn FnOnce() + Send + 'static>;

/// One-shot completion flag.
#[derive(Default)]
pub struct Latch {
    done: Mutex<bool>,
    cv: Condvar,
}

impl Latch {
    fn set(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }
    pub fn is_done(&self) -> bool {
        *self.done.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn wait(&self) {
        let mut g = self.done.lock().unwrap_or_else(|e| e.into_inner());
        while !*g {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
    /// Returns `true` if completed within `d`.
    pub fn wait_timeout(&self, d: Duration) -> bool {
        let end = Instant::now() + d;
        let mut g = self.done.lock().unwrap_or_else(|e| e.into_inner());
        while !*g {
            let now = Instant::now();
            if now >= end {
                return false;
            }
            g = self.cv.wait_timeout(g, end - now).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }
}

struct LatchGuard(Arc<Latch>);
impl Drop for LatchGuard {
    fn drop(&mut self) {
        self.0.set(); // fires even if the job panics
    }
}

#[derive(Clone)]
pub struct TaskHandle {
    latch: Arc<Latch>,
}

impl TaskHandle {
    pub fn is_done(&self) -> bool {
        self.latch.is_done()
    }
    pub fn wait(&self) {
        self.latch.wait()
    }
    pub fn wait_timeout(&self, d: Duration) -> bool {
        self.latch.wait_timeout(d)
    }
}

struct Lane {
    tx: Sender<Job>,
    pending: Arc<AtomicUsize>,
}

/// Places jobs on dedicated threads or on a fixed pool of lanes.
pub struct Scheduler {
    lanes: Vec<Lane>,
    rr: AtomicUsize,
    rng: Mutex<u64>,
}

impl Scheduler {
    /// `lanes` is clamped to at least 1.
    pub fn new(lanes: usize) -> Scheduler {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Scheduler::with_seed(lanes, seed)
    }

    pub fn with_seed(lanes: usize, seed: u64) -> Scheduler {
        let n = lanes.max(1);
        let lanes = (0..n)
            .map(|i| {
                let (tx, rx) = channel::<Job>();
                let pending = Arc::new(AtomicUsize::new(0));
                let p2 = pending.clone();
                std::thread::Builder::new()
                    .name(format!("cadmium-lane-{i}"))
                    .spawn(move || {
                        while let Ok(job) = rx.recv() {
                            let _ = catch_unwind(AssertUnwindSafe(job));
                            p2.fetch_sub(1, Ordering::SeqCst);
                        }
                    })
                    .expect("failed to spawn lane thread");
                Lane { tx, pending }
            })
            .collect();
        Scheduler { lanes, rr: AtomicUsize::new(0), rng: Mutex::new(seed | 1) }
    }

    pub fn lane_count(&self) -> usize {
        self.lanes.len()
    }

    pub fn pending(&self, lane: usize) -> usize {
        self.lanes[lane].pending.load(Ordering::SeqCst)
    }

    fn next_rand(&self) -> u64 {
        let mut s = self.rng.lock().unwrap_or_else(|e| e.into_inner());
        let mut x = *s;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *s = x;
        x
    }

    /// Lane chosen for `exec`; `None` for `Dedicated`.
    pub fn pick_lane(&self, exec: Exec) -> Option<usize> {
        let n = self.lanes.len();
        match exec {
            Exec::Dedicated => None,
            Exec::RoundRobin => Some(self.rr.fetch_add(1, Ordering::SeqCst) % n),
            Exec::Lottery => {
                let loads: Vec<usize> = self.lanes.iter().map(|l| l.pending.load(Ordering::SeqCst)).collect();
                let max = loads.iter().copied().max().unwrap_or(0);
                // Ticket count: idle lanes get the most tickets, every lane at least one.
                let tickets: Vec<u64> = loads.iter().map(|l| (max - l + 1) as u64).collect();
                let total: u64 = tickets.iter().sum();
                let mut r = self.next_rand() % total;
                for (i, t) in tickets.iter().enumerate() {
                    if r < *t {
                        return Some(i);
                    }
                    r -= t;
                }
                Some(n - 1)
            }
        }
    }

    pub fn spawn(&self, exec: Exec, job: Job) -> TaskHandle {
        let latch = Arc::new(Latch::default());
        let guard = LatchGuard(latch.clone());
        let wrapped: Job = Box::new(move || {
            let _g = guard;
            job();
        });
        match self.pick_lane(exec) {
            None => {
                std::thread::Builder::new()
                    .name("cadmium-worker".into())
                    .spawn(wrapped)
                    .expect("failed to spawn worker thread");
            }
            Some(i) => {
                let lane = &self.lanes[i];
                lane.pending.fetch_add(1, Ordering::SeqCst);
                if lane.tx.send(wrapped).is_err() {
                    lane.pending.fetch_sub(1, Ordering::SeqCst);
                }
            }
        }
        TaskHandle { latch }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_parse() {
        assert_eq!(Exec::parse("thread"), Some(Exec::Dedicated));
        assert_eq!(Exec::parse("lottery"), Some(Exec::Lottery));
        assert_eq!(Exec::parse("round_robin"), Some(Exec::RoundRobin));
        assert_eq!(Exec::parse("nope"), None);
    }

    #[test]
    fn round_robin_cycles() {
        let s = Scheduler::new(3);
        let picks: Vec<_> = (0..7).map(|_| s.pick_lane(Exec::RoundRobin).unwrap()).collect();
        assert_eq!(picks, vec![0, 1, 2, 0, 1, 2, 0]);
        assert_eq!(s.pick_lane(Exec::Dedicated), None);
    }

    #[test]
    fn lottery_stays_in_range_and_reaches_all_lanes() {
        let s = Scheduler::with_seed(4, 42);
        let mut seen = [false; 4];
        for _ in 0..200 {
            seen[s.pick_lane(Exec::Lottery).unwrap()] = true;
        }
        assert!(seen.iter().all(|x| *x));
    }

    #[test]
    fn lane_count_is_at_least_one() {
        assert_eq!(Scheduler::new(0).lane_count(), 1);
    }

    #[test]
    fn jobs_run_on_every_exec_mode() {
        let s = Scheduler::new(2);
        let counter = Arc::new(AtomicUsize::new(0));
        let mut hs = vec![];
        for e in [Exec::Dedicated, Exec::RoundRobin, Exec::Lottery] {
            let c = counter.clone();
            hs.push(s.spawn(e, Box::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            })));
        }
        for h in hs {
            assert!(h.wait_timeout(Duration::from_secs(5)));
        }
        assert_eq!(counter.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn panicking_job_still_completes_latch_and_lane_survives() {
        let s = Scheduler::new(1);
        let h = s.spawn(Exec::RoundRobin, Box::new(|| panic!("boom")));
        assert!(h.wait_timeout(Duration::from_secs(5)));
        let h2 = s.spawn(Exec::RoundRobin, Box::new(|| {}));
        assert!(h2.wait_timeout(Duration::from_secs(5)));
    }
}
