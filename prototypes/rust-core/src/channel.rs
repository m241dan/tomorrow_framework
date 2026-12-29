//! A bounded channel that waits when it is full. It holds values of either language as raw memory.
use crate::types::{TypeOps, relocate};
use std::{
    alloc::Layout,
    cell::Cell,
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::SeqCst},
    },
    task::{Context, Poll, Waker},
};

/// Travels with every message.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Meta {
    pub time_ns: i64,
    pub request_id: u64,
    pub trace_id: [u64; 2],
    pub span_id: u64,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Closed;

/// Counts messages by worker, as the runtime design describes, to know when the graph is idle.
#[repr(align(64))]
#[derive(Default)]
struct Pair {
    sent: AtomicU64,
    done: AtomicU64,
}
pub struct Counts(Vec<Pair>);
thread_local! {
    pub static WORKER: Cell<usize> = const { Cell::new(0) };
    /// Channel operations left before a task must let others run.
    pub static BUDGET: Cell<u32> = const { Cell::new(0) };
}
pub const BUDGET_START: u32 = 256;
impl Counts {
    pub fn new(workers: usize) -> Self {
        Counts((0..workers).map(|_| Pair::default()).collect())
    }
    fn sent(&self) {
        self.0[WORKER.get()].sent.fetch_add(1, SeqCst);
    }
    pub fn done(&self) {
        self.0[WORKER.get()].done.fetch_add(1, SeqCst);
    }
    /// Adds up `done` first, so a message can't be counted as done before it is counted as sent.
    pub fn in_flight(&self) -> u64 {
        let done: u64 = self.0.iter().map(|p| p.done.load(SeqCst)).sum();
        self.0.iter().map(|p| p.sent.load(SeqCst)).sum::<u64>() - done
    }
}

/// Tasks waiting for one side of a channel, in order of arrival.
#[derive(Default)]
struct Waiters {
    list: VecDeque<(u64, Waker)>,
    next: u64,
}
impl Waiters {
    fn wait(&mut self, key: &mut u64, w: &Waker) {
        if *key != 0
            && let Some((_, old)) = self.list.iter_mut().find(|(k, _)| k == key)
        {
            old.clone_from(w);
            return;
        }
        self.next += 1;
        *key = self.next;
        self.list.push_back((*key, w.clone()));
    }
    fn remove(&mut self, key: &mut u64) -> bool {
        let k = std::mem::take(key);
        if k == 0 {
            return true;
        }
        match self.list.iter().position(|(x, _)| *x == k) {
            Some(i) => {
                self.list.remove(i);
                true
            }
            None => false,
        }
    }
    fn pop(&mut self) -> Option<Waker> {
        self.list.pop_front().map(|(_, w)| w)
    }
}

struct State {
    head: usize,
    len: usize,
    closed: bool,
    readers: Waiters,
    writers: Waiters,
}

pub struct Channel {
    pub name: String,
    pub ops: &'static TypeOps,
    cap: usize,
    layout: Layout,
    stride: usize,
    value_at: usize,
    buf: *mut u8,
    state: Mutex<State>,
    counts: Arc<Counts>,
}
// SAFETY: `buf` is only touched while `state` is locked, and message types can move between threads.
unsafe impl Send for Channel {}
unsafe impl Sync for Channel {}

/// Uses one unit of this task's budget. When there is none left, asks to be polled again later.
pub fn out_of_budget(cx: &mut Context<'_>) -> bool {
    let left = BUDGET.get();
    if left == 0 {
        cx.waker().wake_by_ref();
        return true;
    }
    BUDGET.set(left - 1);
    false
}

impl Channel {
    pub fn new(name: String, cap: usize, ops: &'static TypeOps, counts: Arc<Counts>) -> Self {
        assert!(cap > 0);
        let (slot, value_at) = Layout::new::<Meta>()
            .extend(Layout::from_size_align(ops.size, ops.align).unwrap())
            .unwrap();
        let slot = slot.pad_to_align();
        let layout = Layout::from_size_align(slot.size() * cap, slot.align()).unwrap();
        let buf = unsafe { std::alloc::alloc(layout) };
        assert!(!buf.is_null());
        let state = Mutex::new(State {
            head: 0,
            len: 0,
            closed: false,
            readers: Waiters::default(),
            writers: Waiters::default(),
        });
        Channel {
            name,
            ops,
            cap,
            layout,
            stride: slot.size(),
            value_at,
            buf,
            state,
            counts,
        }
    }
    fn slot(&self, i: usize) -> *mut u8 {
        let i = if i >= self.cap { i - self.cap } else { i };
        unsafe { self.buf.add(i * self.stride) }
    }

    /// Moves the value out of `src` when it returns `Ready(Ok)`. `key` starts at 0 and belongs to this one send.
    /// # Safety
    /// `src` holds a live value of this channel's type.
    pub unsafe fn poll_send(
        &self,
        cx: &mut Context<'_>,
        key: &mut u64,
        meta: &Meta,
        src: *mut u8,
    ) -> Poll<Result<(), Closed>> {
        if out_of_budget(cx) {
            return Poll::Pending;
        }
        let mut s = self.state.lock().unwrap();
        if s.closed {
            s.writers.remove(key);
            return Poll::Ready(Err(Closed));
        }
        if s.len == self.cap {
            s.writers.wait(key, cx.waker());
            return Poll::Pending;
        }
        s.writers.remove(key);
        self.counts.sent();
        let slot = self.slot(s.head + s.len);
        unsafe {
            slot.cast::<Meta>().write(*meta);
            relocate(self.ops, src, slot.add(self.value_at));
        }
        s.len += 1;
        let reader = s.readers.pop();
        drop(s);
        if let Some(w) = reader {
            w.wake()
        }
        Poll::Ready(Ok(()))
    }

    /// Moves the oldest value into `dst`. After a close, what is still queued comes out first.
    /// # Safety
    /// `dst` has room for a value of this channel's type.
    pub unsafe fn poll_recv(&self, cx: &mut Context<'_>, key: &mut u64, dst: *mut u8) -> Poll<Option<Meta>> {
        if out_of_budget(cx) {
            return Poll::Pending;
        }
        let mut s = self.state.lock().unwrap();
        if s.len == 0 {
            if s.closed {
                s.readers.remove(key);
                return Poll::Ready(None);
            }
            s.readers.wait(key, cx.waker());
            return Poll::Pending;
        }
        s.readers.remove(key);
        let slot = self.slot(s.head);
        let meta = unsafe {
            relocate(self.ops, slot.add(self.value_at), dst);
            slot.cast::<Meta>().read()
        };
        s.head = if s.head + 1 == self.cap { 0 } else { s.head + 1 };
        s.len -= 1;
        let writer = s.writers.pop();
        drop(s);
        if let Some(w) = writer {
            w.wake()
        }
        Poll::Ready(Some(meta))
    }

    /// Ends a wait early. If this waiter was already woken, the wake-up goes to the next one.
    pub fn cancel_send(&self, key: &mut u64) {
        let mut s = self.state.lock().unwrap();
        let next = if !s.writers.remove(key) && s.len < self.cap {
            s.writers.pop()
        } else {
            None
        };
        drop(s);
        if let Some(w) = next {
            w.wake()
        }
    }
    pub fn cancel_recv(&self, key: &mut u64) {
        let mut s = self.state.lock().unwrap();
        let next = if !s.readers.remove(key) && s.len > 0 {
            s.readers.pop()
        } else {
            None
        };
        drop(s);
        if let Some(w) = next {
            w.wake()
        }
    }

    /// Wakes everyone who waits. With `discard`, queued values are dropped as well.
    pub fn close(&self, discard: bool) {
        let mut s = self.state.lock().unwrap();
        s.closed = true;
        while discard && s.len > 0 {
            self.drop_front(&mut s);
        }
        let mut woken = std::mem::take(&mut s.readers.list);
        woken.append(&mut s.writers.list);
        drop(s);
        for (_, w) in woken {
            w.wake()
        }
    }
    fn drop_front(&self, s: &mut State) {
        if let Some(d) = self.ops.drop {
            unsafe { d(self.slot(s.head).add(self.value_at)) }
        }
        s.head = if s.head + 1 == self.cap { 0 } else { s.head + 1 };
        s.len -= 1;
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        let mut s = std::mem::replace(
            self.state.get_mut().unwrap(),
            State {
                head: 0,
                len: 0,
                closed: true,
                readers: Waiters::default(),
                writers: Waiters::default(),
            },
        );
        while s.len > 0 {
            self.drop_front(&mut s);
        }
        unsafe { std::alloc::dealloc(self.buf, self.layout) }
    }
}
