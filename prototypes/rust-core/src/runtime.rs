//! Builds a graph from a config, runs it on worker threads and stops it.
use crate::{
    channel::{BUDGET, BUDGET_START, Channel, Closed, Counts, Meta, WORKER, out_of_budget},
    config::{Config, Mode},
    module::{ModuleCtx, ModuleType, PortDecl, Registry, TaskFuture},
    types::Slot,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::SeqCst},
    },
    task::{Context, Poll, Wake, Waker},
    time::{Duration, Instant},
};

pub type Hook = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Default)]
struct Queue {
    tasks: Mutex<VecDeque<Arc<Task>>>,
    ready: Condvar,
    /// Changed only while `tasks` is locked. Waking a thread that isn't asleep costs a system call for nothing.
    asleep: AtomicBool,
}
type Tasks<'a> = std::sync::MutexGuard<'a, VecDeque<Arc<Task>>>;
impl Queue {
    fn push(&self, t: Arc<Task>) {
        let mut q = self.tasks.lock().unwrap();
        q.push_back(t);
        self.notify(q);
    }
    /// Takes the lock, so that the worker is either asleep already or will see what changed before it sleeps.
    fn nudge(&self) {
        self.notify(self.tasks.lock().unwrap())
    }
    fn notify(&self, q: Tasks<'_>) {
        let asleep = self.asleep.load(SeqCst);
        drop(q);
        if asleep {
            self.ready.notify_one();
        }
    }
    fn sleep(&self, q: Tasks<'_>, limit: Option<Duration>) {
        self.asleep.store(true, SeqCst);
        let q = match limit {
            Some(d) => self.ready.wait_timeout(q, d).unwrap().0,
            None => self.ready.wait(q).unwrap(),
        };
        self.asleep.store(false, SeqCst);
        drop(q);
    }
}

struct Task {
    module: usize,
    worker: usize,
    queued: AtomicBool,
    future: Mutex<Option<TaskFuture>>,
    shared: Arc<Shared>,
}
impl Wake for Task {
    fn wake(self: Arc<Self>) {
        if self.queued.swap(true, SeqCst) {
            return;
        }
        self.shared.active.fetch_add(1, SeqCst);
        self.shared.queues[self.worker].push(self.clone());
    }
    fn wake_by_ref(self: &Arc<Self>) {
        if !self.queued.load(SeqCst) {
            self.clone().wake()
        }
    }
}

/// Everything the threads and the modules share.
pub struct Shared {
    queues: Vec<Queue>,
    /// Tasks that are queued or running. Zero means that nothing can happen without a timer or an outside event.
    active: AtomicUsize,
    live_tasks: AtomicUsize,
    /// Waits, sorted by due time, then place in the config, then the order they were added.
    timers: Mutex<(u64, BTreeMap<(i64, usize, u64), Waker>)>,
    /// The tick's time in a simulated run.
    tick_time: Option<AtomicI64>,
    start: (Instant, i64),
    stop_reason: Mutex<Option<String>>,
    stop_requested: AtomicBool,
    stopping: AtomicBool,
    finished: AtomicBool,
    pub counts: Arc<Counts>,
    pub hook: Hook,
}

impl Shared {
    pub fn now(&self) -> i64 {
        match &self.tick_time {
            Some(t) => t.load(SeqCst),
            None => self.start.1 + self.start.0.elapsed().as_nanos() as i64,
        }
    }
    pub fn stopping(&self) -> bool {
        self.stopping.load(SeqCst)
    }
    pub fn request_stop(&self, reason: &str) {
        self.stop_reason
            .lock()
            .unwrap()
            .get_or_insert_with(|| reason.to_owned());
        self.stop_requested.store(true, SeqCst);
        self.queues[0].nudge();
    }
    /// Ready(false) means that the graph is stopping.
    pub fn poll_sleep(&self, cx: &mut Context<'_>, module: usize, key: &mut u64, due: i64) -> Poll<bool> {
        if self.stopping() {
            if out_of_budget(cx) {
                return Poll::Pending;
            }
            self.cancel_sleep(module, key, due);
            return Poll::Ready(false);
        }
        if self.now() >= due {
            self.cancel_sleep(module, key, due);
            return Poll::Ready(true);
        }
        let mut t = self.timers.lock().unwrap();
        if *key == 0 {
            t.0 += 1;
            *key = t.0;
        }
        t.1.insert((due, module, *key), cx.waker().clone());
        drop(t);
        if WORKER.get() != 0 {
            self.queues[0].nudge();
        }
        Poll::Pending
    }
    pub fn cancel_sleep(&self, module: usize, key: &mut u64, due: i64) {
        if *key != 0 {
            self.timers.lock().unwrap().1.remove(&(due, module, *key));
            *key = 0;
        }
    }

    fn pop(&self, worker: usize) -> Option<Arc<Task>> {
        self.queues[worker].tasks.lock().unwrap().pop_front()
    }

    fn run_task(&self, task: Arc<Task>) {
        task.queued.store(false, SeqCst);
        let waker = Waker::from(task.clone());
        let mut slot = task.future.lock().unwrap();
        if let Some(f) = slot.as_mut() {
            BUDGET.set(BUDGET_START);
            if f.as_mut().poll(&mut Context::from_waker(&waker)).is_ready() {
                *slot = None;
                self.live_tasks.fetch_sub(1, SeqCst);
            }
        }
        drop(slot);
        if self.active.fetch_sub(1, SeqCst) == 1 && task.worker != 0 {
            self.queues[0].nudge();
        }
    }

    fn worker_loop(&self, worker: usize) {
        WORKER.set(worker);
        while !self.finished.load(SeqCst) {
            if let Some(t) = self.pop(worker) {
                self.run_task(t);
                continue;
            }
            let q = self.queues[worker].tasks.lock().unwrap();
            if q.is_empty() && !self.finished.load(SeqCst) {
                self.queues[worker].sleep(q, None);
            }
        }
    }

    /// Lets worker 0 sleep until something is queued for it, or for at most `limit`.
    fn wait(&self, limit: Option<Duration>, still_idle: impl Fn() -> bool) {
        let q = self.queues[0].tasks.lock().unwrap();
        if !q.is_empty() || !still_idle() {
            return;
        }
        self.queues[0].sleep(q, limit);
    }
    fn wake_due(&self, now: i64) -> usize {
        let mut t = self.timers.lock().unwrap();
        let later = t.1.split_off(&(now + 1, 0, 0));
        let due = std::mem::replace(&mut t.1, later);
        drop(t);
        due.into_values().map(Waker::wake).count()
    }
}

#[derive(Debug)]
pub struct StopReport {
    pub reason: String,
    /// Messages still in the graph when the deadline passed.
    pub discarded: u64,
    /// Modules whose waiting coroutine had to be destroyed.
    pub abandoned: Vec<String>,
    pub stop_took: Duration,
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    Running,
    Draining,
    Closing,
    Forced,
}

pub struct Runtime {
    shared: Arc<Shared>,
    tasks: Vec<Arc<Task>>,
    channels: Vec<Arc<Channel>>,
    names: Vec<String>,
    tick_ns: Option<i64>,
    timeout: Duration,
}

/// Lets another thread stop the graph.
#[derive(Clone)]
pub struct StopHandle(Arc<Shared>);
impl StopHandle {
    pub fn request_stop(&self, reason: &str) {
        self.0.request_stop(reason)
    }
}

/// Reads one input port, converting when the writer uses the other language.
pub struct InputPort {
    chan: Arc<Channel>,
    decl: PortDecl,
    convert: Option<Slot>,
    key: u64,
}
impl InputPort {
    fn new(chan: Arc<Channel>, decl: PortDecl) -> Self {
        let convert = (decl.borrow || chan.ops.repr_id != decl.ops.repr_id).then(|| Slot::new(chan.ops));
        InputPort {
            chan,
            decl,
            convert,
            key: 0,
        }
    }
    /// Ready(Some(Err)) is a message this module can't read. When the port borrows, `dst` gets a `Raw`
    /// that is valid until the next call.
    /// # Safety
    /// `dst` has room for the declared type, or for its `Raw` when the port borrows.
    pub unsafe fn poll_recv(&mut self, cx: &mut Context<'_>, dst: *mut u8) -> Poll<Option<Result<Meta, ()>>> {
        let Some(temp) = &mut self.convert else {
            return unsafe { self.chan.poll_recv(cx, &mut self.key, dst) }.map(|m| m.map(Ok));
        };
        temp.clear();
        let Poll::Ready(m) = (unsafe { self.chan.poll_recv(cx, &mut self.key, temp.ptr()) }) else {
            return Poll::Pending;
        };
        let Some(meta) = m else { return Poll::Ready(None) };
        temp.set_live();
        let raw = self.chan.ops.raw.expect("checked when the graph was built");
        if self.decl.borrow {
            unsafe { raw(temp.ptr(), dst) };
            return Poll::Ready(Some(Ok(meta)));
        }
        #[repr(align(16))]
        struct Buf(#[allow(dead_code)] [u8; crate::types::MAX_RAW]);
        let mut buf = std::mem::MaybeUninit::<Buf>::uninit();
        let own = self.decl.ops.own.expect("checked when the graph was built");
        let ok = unsafe {
            raw(temp.ptr(), buf.as_mut_ptr().cast());
            own(buf.as_ptr().cast(), dst)
        };
        temp.clear();
        Poll::Ready(Some(ok.then_some(meta).ok_or(())))
    }
    pub fn cancel(&mut self) {
        if self.key != 0 {
            self.chan.cancel_recv(&mut self.key)
        }
    }
}
impl Drop for InputPort {
    fn drop(&mut self) {
        self.cancel()
    }
}

fn compatible(writer: &PortDecl, reader: &PortDecl) -> bool {
    let (w, r) = (writer.ops, reader.ops);
    if reader.borrow {
        return w.schema_id == r.schema_id && w.raw.is_some();
    }
    w.repr_id == r.repr_id || (w.schema_id == r.schema_id && w.raw.is_some() && r.own.is_some())
}

impl Runtime {
    pub fn create(text: &str, registry: &Registry, hook: Hook) -> Result<Runtime, Vec<String>> {
        let config: Config = serde_json::from_str(text).map_err(|e| vec![format!("parse_error: {e}")])?;
        let workers = config.worker_threads;
        if workers == 0 {
            return Err(vec!["invalid_worker_threads: must be at least 1".into()]);
        }
        let mut errors = Vec::new();

        // Find every type and check every setting before anything is built.
        let mut made = Vec::new();
        for m in &config.modules {
            let Some(kind) = registry.find(&m.kind) else {
                errors.push(format!("unknown_module_type: {:?} in module {:?}", m.kind, m.name));
                continue;
            };
            if m.thread.is_some_and(|t| t >= workers) {
                errors.push(format!("invalid_thread: module {:?}", m.name));
            }
            match (kind.make)(m.config.as_ref().map_or("{}", |c| c.get())) {
                Ok(module) => made.push((m, kind, module)),
                Err(e) => errors.push(format!("invalid_module_config: module {:?}: {e}", m.name)),
            }
        }
        if errors.is_empty() {
            errors = check_wiring(&config, &made);
        }
        if !errors.is_empty() {
            return Err(errors);
        }

        // The first writer decides how a channel holds its values.
        let counts = Arc::new(Counts::new(workers));
        let stop = PortDecl::of::<String>();
        let mut writers: HashMap<&str, &'static crate::types::TypeOps> = HashMap::new();
        for (m, kind, _) in &made {
            for (index, port) in &kind.outputs {
                for c in m.outputs.get(index).into_iter().flatten() {
                    writers.entry(c).or_insert(port.ops);
                }
            }
        }
        let mut channels: BTreeMap<&str, Arc<Channel>> = BTreeMap::new();
        for c in &config.channels {
            channels.insert(
                &c.name,
                Arc::new(Channel::new(
                    c.name.clone(),
                    c.size,
                    writers[c.name.as_str()],
                    counts.clone(),
                )),
            );
        }
        if let Some(ops) = writers.get("tmrw.stop") {
            channels.insert(
                "tmrw.stop",
                Arc::new(Channel::new("tmrw.stop".into(), 1, ops, counts.clone())),
            );
        }

        let simulated = config.time.as_ref().is_some_and(|t| t.mode == Mode::Operations);
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as i64;
        let shared = Arc::new(Shared {
            queues: (0..workers).map(|_| Queue::default()).collect(),
            active: AtomicUsize::new(0),
            live_tasks: AtomicUsize::new(0),
            timers: Mutex::default(),
            tick_time: simulated.then(|| AtomicI64::new(0)),
            start: (Instant::now(), wall),
            stop_reason: Mutex::default(),
            stop_requested: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            counts,
            hook,
        });

        let mut rt = Runtime {
            shared: shared.clone(),
            tasks: vec![],
            channels: channels.values().cloned().collect(),
            names: vec![],
            tick_ns: config.time.as_ref().map(|t| 1_000_000_000 / t.rate_hz as i64),
            timeout: Duration::from_millis(config.shutdown_timeout_ms),
        };
        for (i, (m, kind, module)) in made.into_iter().enumerate() {
            let ctx = ModuleCtx {
                name: m.name.clone(),
                index: i,
                shared: shared.clone(),
                is_source: kind.inputs.is_empty(),
                inputs: m
                    .inputs
                    .iter()
                    .zip(&kind.inputs)
                    .map(|(c, d)| InputPort::new(channels[c.as_str()].clone(), *d))
                    .collect(),
                ports: kind.outputs.iter().map(|(p, _)| *p).collect(),
                outputs: kind
                    .outputs
                    .iter()
                    .map(|(p, _)| m.outputs[p].iter().map(|c| channels[c.as_str()].clone()).collect())
                    .collect(),
            };
            rt.names.push(m.name.clone());
            for f in module.tasks(ctx) {
                rt.add_task(i, m.thread.unwrap_or(i % workers), f);
            }
        }
        if let Some(c) = channels.get("tmrw.stop") {
            rt.names.push("tmrw.stop".into());
            let (mut port, s) = (InputPort::new(c.clone(), stop), shared.clone());
            rt.add_task(
                rt.names.len() - 1,
                0,
                Box::pin(async move {
                    while let Some(m) = crate::module::recv::<String>(&mut port).await {
                        if let Ok((reason, _)) = m {
                            s.request_stop(&reason);
                        }
                        s.counts.done();
                    }
                }),
            );
        }
        Ok(rt)
    }

    fn add_task(&mut self, module: usize, worker: usize, f: TaskFuture) {
        self.shared.live_tasks.fetch_add(1, SeqCst);
        self.tasks.push(Arc::new(Task {
            module,
            worker,
            queued: AtomicBool::new(false),
            future: Mutex::new(Some(f)),
            shared: self.shared.clone(),
        }));
    }

    pub fn stop_handle(&self) -> StopHandle {
        StopHandle(self.shared.clone())
    }

    /// Runs the graph until it has stopped. Uses the calling thread as the first worker.
    pub fn run(self) -> StopReport {
        for t in &self.tasks {
            t.clone().wake();
        }
        let threads: Vec<_> = (1..self.shared.queues.len())
            .map(|w| {
                let s = self.shared.clone();
                std::thread::spawn(move || s.worker_loop(w))
            })
            .collect();
        WORKER.set(0);
        let mut report = self.drive();
        self.shared.finished.store(true, SeqCst);
        for q in &self.shared.queues {
            q.nudge();
        }
        for t in threads {
            t.join().unwrap();
        }
        // No thread is polling now. Dropping a future destroys a paused C++ coroutine with everything in it.
        for t in &self.tasks {
            if t.future.lock().unwrap().take().is_some() {
                report.abandoned.push(self.names[t.module].clone());
            }
        }
        // A queued task and a wait both point back at `shared`, so what is left here would never be freed.
        for q in &self.shared.queues {
            q.tasks.lock().unwrap().clear();
        }
        self.shared.timers.lock().unwrap().1.clear();
        report.reason = self
            .shared
            .stop_reason
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| "every module finished".into());
        report
    }

    fn drive(&self) -> StopReport {
        let s = &self.shared;
        let mut report = StopReport {
            reason: String::new(),
            discarded: 0,
            abandoned: vec![],
            stop_took: Duration::ZERO,
        };
        let (mut phase, mut asked, mut deadline, mut polls) = (Phase::Running, None, None, 0u32);
        loop {
            let task = s.pop(0);
            let busy = task.is_some();
            if let Some(t) = task {
                s.run_task(t);
            }
            polls = polls.wrapping_add(1);
            let idle = !busy && s.active.load(SeqCst) == 0;
            let requested = s.stop_requested.load(SeqCst);
            if requested && asked.is_none() {
                asked = Some(Instant::now());
                deadline = Some(Instant::now() + self.timeout);
            }
            if s.live_tasks.load(SeqCst) == 0 {
                break;
            }

            // A simulated run stops at the end of a tick, so that it always stops at the same one.
            if phase == Phase::Running && requested && (idle || self.tick_ns.is_none()) {
                phase = Phase::Draining;
                s.stopping.store(true, SeqCst);
                for t in &self.tasks {
                    t.clone().wake();
                }
                continue;
            }
            if phase == Phase::Draining && idle && s.counts.in_flight() == 0 {
                phase = Phase::Closing;
                for c in &self.channels {
                    c.close(false);
                }
                continue;
            }
            if (busy && !polls.is_multiple_of(64)) && phase != Phase::Forced {
                continue;
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                if phase == Phase::Forced {
                    // Give everyone a moment to notice, and no longer.
                    if idle || deadline.is_some_and(|d| Instant::now() >= d + Duration::from_millis(50)) {
                        break;
                    }
                    if !busy {
                        s.wait(Some(Duration::from_millis(1)), || true);
                    }
                    continue;
                }
                report.discarded = s.counts.in_flight();
                phase = Phase::Forced;
                s.stopping.store(true, SeqCst);
                for c in &self.channels {
                    c.close(true);
                }
                continue;
            }
            if phase == Phase::Running && self.next_wait(busy, idle) {
                continue;
            }
            if !busy && phase != Phase::Running {
                s.wait(Some(Duration::from_millis(1)), || true);
            }
        }
        report.stop_took = asked.map_or(Duration::ZERO, |a| a.elapsed());
        report
    }

    /// Fires timers, or sleeps when nothing is due.
    fn next_wait(&self, busy: bool, idle: bool) -> bool {
        let s = &self.shared;
        let first = s.timers.lock().unwrap().1.first_key_value().map(|(k, _)| k.0);
        match (&s.tick_time, first, self.tick_ns) {
            (Some(now), Some(due), Some(tick)) if idle => {
                let next = (due + tick - 1).div_euclid(tick) * tick;
                now.store(next, SeqCst);
                s.wake_due(next);
            }
            (None, Some(due), _) if due <= s.now() => {
                s.wake_due(s.now());
            }
            _ if busy => {}
            (None, Some(due), _) => s.wait(Some(Duration::from_nanos((due - s.now()).max(0) as u64)), || {
                !s.stop_requested.load(SeqCst)
            }),
            (Some(_), _, _) if !idle => s.wait(None, || s.active.load(SeqCst) != 0),
            _ => s.wait(None, || {
                !s.stop_requested.load(SeqCst)
                    && s.live_tasks.load(SeqCst) != 0
                    && s.timers.lock().unwrap().1.is_empty()
            }),
        }
        true
    }
}

fn check_wiring(
    config: &Config,
    made: &[(&crate::config::Module, &ModuleType, Box<dyn crate::module::Module>)],
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut ends: BTreeMap<&str, (Vec<(&str, PortDecl)>, Vec<(&str, PortDecl)>)> = BTreeMap::new();
    for c in &config.channels {
        if c.size == 0 {
            errors.push(format!("invalid_size: channel {:?}", c.name));
        }
        if ends.insert(&c.name, Default::default()).is_some() {
            errors.push(format!("duplicate_channel: {:?}", c.name));
        }
    }
    ends.insert("tmrw.stop", (vec![], vec![("the framework", PortDecl::of::<String>())]));
    for (m, kind, _) in made {
        if m.inputs.len() != kind.inputs.len() {
            errors.push(format!(
                "wrong_inputs: module {:?} takes {} inputs, got {}",
                m.name,
                kind.inputs.len(),
                m.inputs.len()
            ));
        }
        for (c, d) in m.inputs.iter().zip(&kind.inputs) {
            match ends.get_mut(c.as_str()) {
                Some(e) => e.1.push((&m.name, *d)),
                None => errors.push(format!("unknown_channel: {c:?} in module {:?}", m.name)),
            }
        }
        for (p, d) in &kind.outputs {
            let Some(list) = m.outputs.get(p) else {
                errors.push(format!(
                    "unconnected_port: port {p} of module {:?}; list it as [] if it is unused",
                    m.name
                ));
                continue;
            };
            for c in list {
                match ends.get_mut(c.as_str()) {
                    Some(e) => e.0.push((&m.name, *d)),
                    None => errors.push(format!("unknown_channel: {c:?} in module {:?}", m.name)),
                }
            }
        }
        for p in m.outputs.keys().filter(|p| !kind.outputs.iter().any(|(q, _)| q == *p)) {
            errors.push(format!("unknown_port: port {p} of module {:?}", m.name));
        }
    }
    for (c, (writers, readers)) in &ends {
        if *c == "tmrw.stop" && writers.is_empty() {
            continue;
        }
        if writers.is_empty() {
            errors.push(format!("channel_without_writer: {c:?}"));
        }
        if readers.is_empty() {
            errors.push(format!("channel_without_reader: {c:?}"));
        }
        for (wm, w) in writers {
            if w.ops.repr_id != writers[0].1.ops.repr_id {
                errors.push(format!(
                    "type_mismatch: channel {c:?}: {:?} and {wm:?} write different types or in different languages",
                    writers[0].0
                ));
            }
            for (rm, r) in readers.iter().filter(|(_, r)| !compatible(w, r)) {
                errors.push(format!(
                    "type_mismatch: channel {c:?}: {wm:?} writes {:?} but {rm:?} reads {:?}",
                    w.ops.name(),
                    r.ops.name()
                ));
            }
        }
    }
    errors
}

/// Sends one value. Cancels its wait when it is dropped.
/// # Safety
/// `src` holds a live value of the channel's type.
pub unsafe fn poll_send(
    ctx: &ModuleCtx,
    port: usize,
    chan: usize,
    cx: &mut Context<'_>,
    key: &mut u64,
    meta: &Meta,
    src: *mut u8,
) -> Poll<Result<(), Closed>> {
    let c = &ctx.outputs[port][chan];
    // Nothing new enters a graph that is stopping. A source that ignores the refusal and tries again forever
    // runs out of budget, so it can't hold up the stop.
    if ctx.is_source && ctx.shared.stopping() {
        if out_of_budget(cx) {
            return Poll::Pending;
        }
        c.cancel_send(key);
        return Poll::Ready(Err(Closed));
    }
    unsafe { c.poll_send(cx, key, meta, src) }
}
