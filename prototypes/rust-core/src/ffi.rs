//! The boundary with C++. Each C++ coroutine is polled as if it were a Rust future.
use crate::{
    channel::Meta,
    module::{Module, ModuleCtx, ModuleType, PortDecl, Registry, TaskFuture},
    runtime::{InputPort, poll_send},
    types::TypeOps,
};
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    future::Future,
    pin::Pin,
    slice,
    sync::Arc,
    task::{Context, Poll, Waker},
};

#[repr(C)]
#[derive(Clone, Copy)]
struct CPort {
    index: u32,
    borrow: bool,
    ops: &'static TypeOps,
}

/// What `TMRW_REGISTER_MODULE` fills in.
#[repr(C)]
pub struct CModuleType {
    name: *const u8,
    name_len: usize,
    inputs: *const CPort,
    input_count: usize,
    outputs: *const CPort,
    output_count: usize,
    /// Returns null and fills the error text when the settings are wrong.
    make: unsafe extern "C" fn(*const u8, usize, *mut c_void) -> *mut c_void,
    start: unsafe extern "C" fn(*mut c_void, *const CppCtx),
    /// True when the coroutine has finished.
    poll: unsafe extern "C" fn(*mut c_void, usize, *mut c_void) -> bool,
    drop_task: unsafe extern "C" fn(*mut c_void, usize),
    destroy: unsafe extern "C" fn(*mut c_void),
}
// SAFETY: constant data and function pointers, filled in before main.
unsafe impl Sync for CModuleType {}
unsafe extern "C" {
    fn tmrw_cpp_modules(count: *mut usize) -> *const *const CModuleType;
}

/// What C++ sees as an opaque `tmrw_ctx`. Each input belongs to one coroutine.
pub struct CppCtx {
    ctx: ModuleCtx,
    inputs: Vec<UnsafeCell<InputPort>>,
}

struct CppModule {
    ptr: *mut c_void,
    kind: &'static CModuleType,
}
impl Drop for CppModule {
    fn drop(&mut self) {
        unsafe { (self.kind.destroy)(self.ptr) }
    }
}

struct Running {
    module: CppModule,
    _ctx: Box<CppCtx>,
} // the module is destroyed before its context
// SAFETY: all tasks of a module run on one worker, and after a stop only the stopping thread touches them.
unsafe impl Send for Running {}
unsafe impl Sync for Running {}

struct CppTask {
    module: Arc<Running>,
    index: usize,
}
impl Future for CppTask {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let m = &self.module.module;
        if unsafe { (m.kind.poll)(m.ptr, self.index, (cx as *mut Context<'_>).cast()) } {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
/// Destroys the coroutine, wherever it is paused. Its local variables are destroyed with it.
impl Drop for CppTask {
    fn drop(&mut self) {
        unsafe { (self.module.module.kind.drop_task)(self.module.module.ptr, self.index) }
    }
}

impl Module for CppModule {
    fn tasks(self: Box<Self>, mut ctx: ModuleCtx) -> Vec<TaskFuture> {
        let inputs: Vec<_> = std::mem::take(&mut ctx.inputs)
            .into_iter()
            .map(UnsafeCell::new)
            .collect();
        let count = inputs.len().max(1);
        let c = Box::new(CppCtx { ctx, inputs });
        unsafe { (self.kind.start)(self.ptr, &*c) };
        let module = Arc::new(Running { module: *self, _ctx: c });
        (0..count)
            .map(|index| {
                Box::pin(CppTask {
                    module: module.clone(),
                    index,
                }) as TaskFuture
            })
            .collect()
    }
}

/// Adds every C++ module that registered itself before `main`.
pub fn add_cpp_modules(r: &mut Registry) -> Result<(), String> {
    let mut n = 0;
    let list = unsafe {
        let p = tmrw_cpp_modules(&mut n);
        if n == 0 { &[] } else { slice::from_raw_parts(p, n) }
    };
    for &kind in list {
        let kind: &'static CModuleType = unsafe { &*kind };
        let ports = |p: *const CPort, n| {
            if n == 0 {
                &[][..]
            } else {
                unsafe { slice::from_raw_parts(p, n) }
            }
        };
        let name =
            str::from_utf8(unsafe { slice::from_raw_parts(kind.name, kind.name_len) }).map_err(|e| e.to_string())?;
        r.add(
            name,
            ModuleType {
                inputs: ports(kind.inputs, kind.input_count)
                    .iter()
                    .map(|p| PortDecl {
                        ops: p.ops,
                        borrow: p.borrow,
                    })
                    .collect(),
                outputs: ports(kind.outputs, kind.output_count)
                    .iter()
                    .map(|p| {
                        (
                            p.index,
                            PortDecl {
                                ops: p.ops,
                                borrow: false,
                            },
                        )
                    })
                    .collect(),
                make: Box::new(move |json| {
                    let mut error = String::new();
                    let ptr = unsafe { (kind.make)(json.as_ptr(), json.len(), (&raw mut error).cast()) };
                    if ptr.is_null() {
                        Err(error)
                    } else {
                        Ok(Box::new(CppModule { ptr, kind }))
                    }
                }),
            },
        )?;
    }
    Ok(())
}

// What C++ calls. A panic in any of these ends the program instead of unwinding into C++.
const PENDING: i32 = 0;
const READY: i32 = 1;
const CLOSED: i32 = 2;
const UNREADABLE: i32 = 3;

unsafe fn context<'a>(cx: *mut c_void) -> &'a mut Context<'a> {
    unsafe { &mut *cx.cast() }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_error_text(out: *mut c_void, text: *const u8, len: usize) {
    unsafe { *out.cast::<String>() = String::from_utf8_lossy(slice::from_raw_parts(text, len)).into_owned() }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_recv(c: &CppCtx, input: usize, cx: *mut c_void, dst: *mut u8, meta: *mut Meta) -> i32 {
    match unsafe { (*c.inputs[input].get()).poll_recv(context(cx), dst) } {
        Poll::Pending => PENDING,
        Poll::Ready(None) => CLOSED,
        Poll::Ready(Some(Err(()))) => UNREADABLE,
        Poll::Ready(Some(Ok(m))) => {
            unsafe { meta.write(m) };
            READY
        }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_recv_cancel(c: &CppCtx, input: usize) {
    unsafe { (*c.inputs[input].get()).cancel() }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_send(
    c: &CppCtx,
    port: usize,
    chan: usize,
    cx: *mut c_void,
    key: &mut u64,
    meta: &Meta,
    src: *mut u8,
) -> i32 {
    match unsafe { poll_send(&c.ctx, port, chan, context(cx), key, meta, src) } {
        Poll::Pending => PENDING,
        Poll::Ready(Ok(())) => READY,
        Poll::Ready(Err(_)) => CLOSED,
    }
}
#[unsafe(no_mangle)]
extern "C" fn tmrw_send_cancel(c: &CppCtx, port: usize, chan: usize, key: &mut u64) {
    if *key != 0 {
        c.ctx.outputs[port][chan].cancel_send(key)
    }
}
#[unsafe(no_mangle)]
extern "C" fn tmrw_fan_out(c: &CppCtx, port: usize) -> usize {
    c.ctx.outputs[port].len()
}
#[unsafe(no_mangle)]
extern "C" fn tmrw_done(c: &CppCtx) {
    c.ctx.shared.counts.done()
}
#[unsafe(no_mangle)]
extern "C" fn tmrw_now(c: &CppCtx) -> i64 {
    c.ctx.shared.now()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_stopping(c: &CppCtx, cx: *mut c_void) -> i32 {
    if !c.ctx.shared.stopping() {
        READY
    } else if crate::channel::out_of_budget(unsafe { context(cx) }) {
        PENDING
    } else {
        CLOSED
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_sleep(c: &CppCtx, cx: *mut c_void, key: &mut u64, due: i64) -> i32 {
    match c.ctx.shared.poll_sleep(unsafe { context(cx) }, c.ctx.index, key, due) {
        Poll::Pending => PENDING,
        Poll::Ready(true) => READY,
        Poll::Ready(false) => CLOSED,
    }
}
#[unsafe(no_mangle)]
extern "C" fn tmrw_sleep_cancel(c: &CppCtx, key: &mut u64, due: i64) {
    c.ctx.shared.cancel_sleep(c.ctx.index, key, due)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_report(c: &CppCtx, text: *const u8, len: usize) {
    (c.ctx.shared.hook)(
        &c.ctx.name,
        &String::from_utf8_lossy(unsafe { slice::from_raw_parts(text, len) }),
    )
}
/// Lets a C++ thread wake the coroutine later.
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_waker_new(cx: *mut c_void) -> *mut c_void {
    Box::into_raw(Box::new(unsafe { context(cx) }.waker().clone())).cast()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn tmrw_waker_end(w: *mut c_void, wake: bool) {
    let w = unsafe { Box::from_raw(w.cast::<Waker>()) };
    if wake {
        w.wake()
    }
}
