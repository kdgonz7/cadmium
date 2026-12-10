use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What a channel does when a send arrives and the queue is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    /// Backpressure: the sender waits for space.
    Block,
    /// The incoming message is dropped (mutex pattern: the current holder wins).
    DropNewest,
    /// The oldest queued message is evicted in favour of the incoming one.
    DropOldest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    ZeroCapacity,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::ZeroCapacity => write!(f, "channel capacity must be at least 1"),
        }
    }
}
impl std::error::Error for ConfigError {}

/// Validated channel configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    capacity: usize,
    overflow: Overflow,
}

impl Config {
    pub fn new(capacity: usize, overflow: Overflow) -> Result<Config, ConfigError> {
        if capacity == 0 {
            return Err(ConfigError::ZeroCapacity);
        }
        Ok(Config { capacity, overflow })
    }
    /// FIFO queue with backpressure.
    pub fn queue(capacity: usize) -> Result<Config, ConfigError> {
        Config::new(capacity, Overflow::Block)
    }
    /// Single slot; sends while occupied are dropped (try-lock semantics).
    pub fn mutex() -> Config {
        Config { capacity: 1, overflow: Overflow::DropNewest }
    }
    /// Single slot; a new send replaces the old value ("latest wins").
    pub fn latest() -> Config {
        Config { capacity: 1, overflow: Overflow::DropOldest }
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }
    pub fn overflow(&self) -> Overflow {
        self.overflow
    }
}

impl Default for Config {
    fn default() -> Self {
        Config { capacity: 1024, overflow: Overflow::Block }
    }
}

/// Result of a successful `send`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Queued,
    /// The incoming message was discarded (`Overflow::DropNewest`).
    DroppedIncoming,
    /// The oldest message was evicted to make room (`Overflow::DropOldest`).
    EvictedOldest,
}

/// The channel is closed; the unsent message is handed back.
#[derive(Debug, PartialEq, Eq)]
pub struct SendError<T>(pub T);

/// The channel is closed and drained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

impl fmt::Display for Closed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "channel closed")
    }
}
impl std::error::Error for Closed {}

#[derive(Debug, PartialEq, Eq)]
pub enum RecvStatus<T> {
    Message(T),
    /// Timed out / nothing available.
    Empty,
    Closed,
}

/// Payloads that can be consumed one bit at a time (MSB first within each byte).
pub trait Encode {
    fn encode(&self) -> Vec<u8>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    pub sent: u64,
    pub received: u64,
    pub dropped: u64,
}

struct BitCursor {
    bytes: Vec<u8>,
    pos: usize, // bit position
}

impl BitCursor {
    fn next_bit(&mut self) -> Option<bool> {
        let byte = *self.bytes.get(self.pos / 8)?;
        let bit = (byte >> (7 - (self.pos % 8))) & 1 == 1;
        self.pos += 1;
        Some(bit)
    }
    fn exhausted(&self) -> bool {
        self.pos >= self.bytes.len() * 8
    }
}

struct Inner<T> {
    queue: VecDeque<T>,
    closed: bool,
    bits: Option<BitCursor>,
}

pub struct Channel<T> {
    cfg: Config,
    inner: Mutex<Inner<T>>,
    not_empty: Condvar,
    not_full: Condvar,
    sent: AtomicU64,
    received: AtomicU64,
    dropped: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl<T> Channel<T> {
    pub fn new(cfg: Config) -> Self {
        Channel {
            cfg,
            inner: Mutex::new(Inner { queue: VecDeque::new(), closed: false, bits: None }),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
            sent: AtomicU64::new(0),
            received: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    pub fn config(&self) -> Config {
        self.cfg
    }

    pub fn send(&self, v: T) -> Result<SendOutcome, SendError<T>> {
        let mut g = lock(&self.inner);
        loop {
            if g.closed {
                return Err(SendError(v));
            }
            if g.queue.len() < self.cfg.capacity {
                g.queue.push_back(v);
                self.sent.fetch_add(1, Ordering::SeqCst);
                self.not_empty.notify_one();
                return Ok(SendOutcome::Queued);
            }
            match self.cfg.overflow {
                Overflow::Block => {
                    g = self.not_full.wait(g).unwrap_or_else(|e| e.into_inner());
                }
                Overflow::DropNewest => {
                    self.sent.fetch_add(1, Ordering::SeqCst);
                    self.dropped.fetch_add(1, Ordering::SeqCst);
                    return Ok(SendOutcome::DroppedIncoming);
                }
                Overflow::DropOldest => {
                    g.queue.pop_front();
                    g.queue.push_back(v);
                    self.sent.fetch_add(1, Ordering::SeqCst);
                    self.dropped.fetch_add(1, Ordering::SeqCst);
                    self.not_empty.notify_one();
                    return Ok(SendOutcome::EvictedOldest);
                }
            }
        }
    }

    fn pop(&self, g: &mut Inner<T>) -> Option<T> {
        let v = g.queue.pop_front()?;
        g.bits = None; // whole-message receive discards a partially read message
        self.received.fetch_add(1, Ordering::SeqCst);
        self.not_full.notify_one();
        Some(v)
    }

    pub fn try_recv(&self) -> Option<T> {
        let mut g = lock(&self.inner);
        self.pop(&mut g)
    }

    /// Waits until `deadline` (forever if `None`).
    pub fn recv_deadline(&self, deadline: Option<Instant>) -> RecvStatus<T> {
        let mut g = lock(&self.inner);
        loop {
            if let Some(v) = self.pop(&mut g) {
                return RecvStatus::Message(v);
            }
            if g.closed {
                return RecvStatus::Closed;
            }
            match deadline {
                None => g = self.not_empty.wait(g).unwrap_or_else(|e| e.into_inner()),
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return RecvStatus::Empty;
                    }
                    g = self.not_empty.wait_timeout(g, d - now).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
        }
    }

    pub fn recv_timeout(&self, d: Duration) -> RecvStatus<T> {
        self.recv_deadline(Some(Instant::now() + d))
    }

    /// Blocks until a message arrives or the channel is closed and drained.
    pub fn recv(&self) -> Result<T, Closed> {
        match self.recv_deadline(None) {
            RecvStatus::Message(v) => Ok(v),
            _ => Err(Closed),
        }
    }

    /// Closes the channel. Queued messages remain receivable.
    pub fn close(&self) {
        let mut g = lock(&self.inner);
        g.closed = true;
        drop(g);
        self.not_empty.notify_all();
        self.not_full.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        lock(&self.inner).closed
    }
    pub fn len(&self) -> usize {
        lock(&self.inner).queue.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn stats(&self) -> Stats {
        // Take the lock so the snapshot is consistent with the queue length.
        let _g = lock(&self.inner);
        Stats {
            sent: self.sent.load(Ordering::SeqCst),
            received: self.received.load(Ordering::SeqCst),
            dropped: self.dropped.load(Ordering::SeqCst),
        }
    }
    /// Consistent `(stats, len)` pair, used to check the accounting invariant.
    pub fn snapshot(&self) -> (Stats, usize) {
        let g = lock(&self.inner);
        (
            Stats {
                sent: self.sent.load(Ordering::SeqCst),
                received: self.received.load(Ordering::SeqCst),
                dropped: self.dropped.load(Ordering::SeqCst),
            },
            g.queue.len(),
        )
    }
}

impl<T: Clone> Channel<T> {
    /// Most recently queued message, without consuming it.
    pub fn peek(&self) -> Option<T> {
        lock(&self.inner).queue.back().cloned()
    }
}

impl<T: Encode> Channel<T> {
    fn next_bit_locked(&self, g: &mut Inner<T>) -> Option<bool> {
        loop {
            if let Some(c) = g.bits.as_mut() {
                if let Some(b) = c.next_bit() {
                    if c.exhausted() {
                        g.bits = None;
                    }
                    return Some(b);
                }
                g.bits = None;
            }
            let v = g.queue.pop_front()?;
            self.received.fetch_add(1, Ordering::SeqCst);
            self.not_full.notify_one();
            let bytes = v.encode();
            if !bytes.is_empty() {
                g.bits = Some(BitCursor { bytes, pos: 0 });
            }
        }
    }

    /// Non-blocking bit read. `Ok(None)` = nothing available yet.
    pub fn try_recv_bit(&self) -> Result<Option<bool>, Closed> {
        let mut g = lock(&self.inner);
        match self.next_bit_locked(&mut g) {
            Some(b) => Ok(Some(b)),
            None if g.closed => Err(Closed),
            None => Ok(None),
        }
    }

    pub fn recv_bit_deadline(&self, deadline: Option<Instant>) -> RecvStatus<bool> {
        let mut g = lock(&self.inner);
        loop {
            if let Some(b) = self.next_bit_locked(&mut g) {
                return RecvStatus::Message(b);
            }
            if g.closed {
                return RecvStatus::Closed;
            }
            match deadline {
                None => g = self.not_empty.wait(g).unwrap_or_else(|e| e.into_inner()),
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return RecvStatus::Empty;
                    }
                    g = self.not_empty.wait_timeout(g, d - now).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
        }
    }
}

impl Encode for Vec<u8> {
    fn encode(&self) -> Vec<u8> {
        self.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn ch<T>(cap: usize, o: Overflow) -> Channel<T> {
        Channel::new(Config::new(cap, o).unwrap())
    }

    #[test]
    fn zero_capacity_rejected() {
        assert_eq!(Config::new(0, Overflow::Block), Err(ConfigError::ZeroCapacity));
        assert!(Config::queue(0).is_err());
    }

    #[test]
    fn fifo_order() {
        let c = ch(8, Overflow::Block);
        for i in 0..5 {
            c.send(i).unwrap();
        }
        let got: Vec<_> = (0..5).map(|_| c.try_recv().unwrap()).collect();
        assert_eq!(got, vec![0, 1, 2, 3, 4]);
        assert!(c.try_recv().is_none());
    }

    #[test]
    fn drop_newest_is_mutex_pattern() {
        let c = Channel::new(Config::mutex());
        assert_eq!(c.send(1).unwrap(), SendOutcome::Queued);
        assert_eq!(c.send(2).unwrap(), SendOutcome::DroppedIncoming);
        assert_eq!(c.try_recv(), Some(1));
        assert_eq!(c.stats().dropped, 1);
    }

    #[test]
    fn drop_oldest_keeps_latest() {
        let c = Channel::new(Config::latest());
        c.send(1).unwrap();
        assert_eq!(c.send(2).unwrap(), SendOutcome::EvictedOldest);
        assert_eq!(c.send(3).unwrap(), SendOutcome::EvictedOldest);
        assert_eq!(c.peek(), Some(3));
        assert_eq!(c.peek(), Some(3), "peek must not consume");
        assert_eq!(c.try_recv(), Some(3));
    }

    #[test]
    fn drop_oldest_multi_slot_evicts_front() {
        let c = ch(2, Overflow::DropOldest);
        for i in 1..=4 {
            c.send(i).unwrap();
        }
        assert_eq!(c.try_recv(), Some(3));
        assert_eq!(c.try_recv(), Some(4));
    }

    #[test]
    fn block_applies_backpressure() {
        let c = Arc::new(ch(1, Overflow::Block));
        c.send(1).unwrap();
        let c2 = c.clone();
        let h = thread::spawn(move || c2.send(2).unwrap());
        thread::sleep(Duration::from_millis(30));
        assert_eq!(c.len(), 1, "second send must still be blocked");
        assert_eq!(c.recv().unwrap(), 1);
        assert_eq!(h.join().unwrap(), SendOutcome::Queued);
        assert_eq!(c.recv().unwrap(), 2);
    }

    #[test]
    fn close_drains_then_reports_closed() {
        let c = ch(4, Overflow::Block);
        c.send(7).unwrap();
        c.close();
        assert_eq!(c.send(8), Err(SendError(8)));
        assert_eq!(c.recv(), Ok(7));
        assert_eq!(c.recv(), Err(Closed));
        assert_eq!(c.recv_timeout(Duration::from_millis(1)), RecvStatus::Closed);
    }

    #[test]
    fn close_wakes_blocked_receiver_and_sender() {
        let c = Arc::new(ch::<i32>(1, Overflow::Block));
        let r = { let c = c.clone(); thread::spawn(move || c.recv()) };
        thread::sleep(Duration::from_millis(20));
        c.close();
        assert_eq!(r.join().unwrap(), Err(Closed));

        let c = Arc::new(ch::<i32>(1, Overflow::Block));
        c.send(1).unwrap();
        let s = { let c = c.clone(); thread::spawn(move || c.send(2)) };
        thread::sleep(Duration::from_millis(20));
        c.close();
        assert_eq!(s.join().unwrap(), Err(SendError(2)));
    }

    #[test]
    fn recv_timeout_reports_empty() {
        let c = ch::<i32>(1, Overflow::Block);
        assert_eq!(c.recv_timeout(Duration::from_millis(5)), RecvStatus::Empty);
    }

    #[test]
    fn bits_are_msb_first_and_span_messages() {
        let c: Channel<Vec<u8>> = ch(4, Overflow::Block);
        c.send(vec![0b1010_0000]).unwrap();
        c.send(vec![0xFF]).unwrap();
        let mut bits = vec![];
        for _ in 0..16 {
            bits.push(c.try_recv_bit().unwrap().unwrap());
        }
        assert_eq!(&bits[..4], &[true, false, true, false]);
        assert!(bits[8..].iter().all(|b| *b));
        assert_eq!(c.try_recv_bit(), Ok(None));
        assert_eq!(c.stats().received, 2);
        c.close();
        assert_eq!(c.try_recv_bit(), Err(Closed));
    }

    #[test]
    fn whole_receive_discards_partial_bits() {
        let c: Channel<Vec<u8>> = ch(4, Overflow::Block);
        c.send(vec![0xFF]).unwrap();
        c.send(vec![0x00]).unwrap();
        assert_eq!(c.try_recv_bit(), Ok(Some(true)));
        assert_eq!(c.try_recv(), Some(vec![0x00]));
        assert_eq!(c.try_recv_bit(), Ok(None));
    }

    #[test]
    fn empty_payloads_are_skipped_by_bit_reader() {
        let c: Channel<Vec<u8>> = ch(4, Overflow::Block);
        c.send(vec![]).unwrap();
        c.send(vec![0x80]).unwrap();
        assert_eq!(c.try_recv_bit(), Ok(Some(true)));
    }

    #[test]
    fn accounting_invariant_holds_under_contention() {
        let c = Arc::new(ch::<u32>(3, Overflow::DropOldest));
        let mut hs = vec![];
        for t in 0..4 {
            let c = c.clone();
            hs.push(thread::spawn(move || {
                for i in 0..500 {
                    c.send(t * 1000 + i).unwrap();
                    if i % 3 == 0 {
                        let _ = c.try_recv();
                    }
                    let (s, len) = c.snapshot();
                    assert!(len <= 3);
                    assert_eq!(s.sent, s.received + s.dropped + len as u64);
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        let (s, len) = c.snapshot();
        assert_eq!(s.sent, 2000);
        assert_eq!(s.sent, s.received + s.dropped + len as u64);
    }

    #[test]
    fn multiple_receivers_share_one_channel() {
        let c = Arc::new(ch::<u32>(16, Overflow::Block));
        let total = Arc::new(AtomicU64::new(0));
        let mut hs = vec![];
        for _ in 0..3 {
            let (c, total) = (c.clone(), total.clone());
            hs.push(thread::spawn(move || {
                while let Ok(v) = c.recv() {
                    total.fetch_add(v as u64, Ordering::SeqCst);
                }
            }));
        }
        for i in 1..=100 {
            c.send(i).unwrap();
        }
        c.close();
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(total.load(Ordering::SeqCst), 5050);
    }
}
