//! What a Rust module looks like. A handler is a plain struct with plain methods, and `handler_module!` wires it up.
use crate::{
    channel::{Channel, Closed, Meta},
    runtime::{InputPort, Shared, poll_send},
    types::{Convert, Message, TypeOps},
};
use std::{
    collections::BTreeMap,
    future::Future,
    marker::PhantomData,
    mem::{ManuallyDrop, MaybeUninit},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

pub type TaskFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

#[derive(Clone, Copy)]
pub struct PortDecl {
    pub ops: &'static TypeOps,
    pub borrow: bool,
}
impl PortDecl {
    pub fn of<T: Message>() -> Self {
        PortDecl {
            ops: T::OPS,
            borrow: false,
        }
    }
}

pub struct ModuleCtx {
    pub name: String,
    pub index: usize,
    pub shared: Arc<Shared>,
    pub is_source: bool,
    pub inputs: Vec<InputPort>,
    /// By position in `ModuleType::outputs`.
    pub outputs: Vec<Vec<Arc<Channel>>>,
    pub ports: Vec<u32>,
}
impl ModuleCtx {
    pub fn position(&self, port: u32) -> usize {
        self.ports.iter().position(|p| *p == port).expect("declared port")
    }
}

pub trait Module {
    fn tasks(self: Box<Self>, ctx: ModuleCtx) -> Vec<TaskFuture>;
}
type Make = Box<dyn Fn(&str) -> Result<Box<dyn Module>, String> + Send + Sync>;
pub struct ModuleType {
    pub inputs: Vec<PortDecl>,
    pub outputs: Vec<(u32, PortDecl)>,
    pub make: Make,
}

/// Holds modules of both languages under one set of names.
#[derive(Default)]
pub struct Registry(BTreeMap<String, ModuleType>);
impl Registry {
    pub fn add(&mut self, name: &str, m: ModuleType) -> Result<(), String> {
        if self.0.contains_key(name) {
            return Err(format!("duplicate_type: {name}"));
        }
        self.0.insert(name.into(), m);
        Ok(())
    }
    pub fn find(&self, name: &str) -> Option<&ModuleType> {
        self.0.get(name)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

/// What a handler method takes: a value of its own, or a `Ref` that reads the message in place.
pub trait Input: 'static {
    type Arg<'a>;
    type Storage: Send;
    const DECL: PortDecl;
    /// # Safety
    /// `s` was filled by the port. Called once for each message.
    unsafe fn take<'a>(s: &'a mut MaybeUninit<Self::Storage>) -> Option<Self::Arg<'a>>;
}
pub struct Own<T>(PhantomData<T>);
impl<T: Message> Input for Own<T> {
    type Arg<'a> = T;
    type Storage = T;
    const DECL: PortDecl = PortDecl {
        ops: T::OPS,
        borrow: false,
    };
    unsafe fn take(s: &mut MaybeUninit<T>) -> Option<T> {
        Some(unsafe { s.assume_init_read() })
    }
}
pub struct InPlace<T>(PhantomData<T>);
pub struct SendRaw<R>(R);
// SAFETY: the pointers lead into a value that is `Send`, and move only together with it.
unsafe impl<R> Send for SendRaw<R> {}
impl<T: Convert> Input for InPlace<T> {
    type Arg<'a> = T::Ref<'a>;
    type Storage = SendRaw<T::Raw>;
    const DECL: PortDecl = PortDecl {
        ops: T::OPS,
        borrow: true,
    };
    unsafe fn take<'a>(s: &'a mut MaybeUninit<Self::Storage>) -> Option<T::Ref<'a>> {
        unsafe { T::borrow(&s.assume_init_ref().0) }
    }
}

/// Fills `dst` with the next message. None when the input has closed.
pub async fn fill<I: Input>(port: &mut InputPort, dst: &mut MaybeUninit<I::Storage>) -> Option<Result<Meta, ()>> {
    // SAFETY: `dst` has the layout that the port's declaration promises.
    std::future::poll_fn(|cx| unsafe { port.poll_recv(cx, dst.as_mut_ptr().cast()) }).await
}
pub async fn recv<T: Message>(port: &mut InputPort) -> Option<Result<(T, Meta), ()>> {
    let mut slot = MaybeUninit::<T>::uninit();
    fill::<Own<T>>(port, &mut slot)
        .await
        .map(|r| r.map(|m| (unsafe { slot.assume_init_read() }, m)))
}

struct Send_<'a, T: Message> {
    ctx: &'a ModuleCtx,
    port: usize,
    chan: usize,
    key: u64,
    meta: Meta,
    value: Option<ManuallyDrop<T>>,
}
impl<T: Message> Unpin for Send_<'_, T> {}
impl<T: Message> Future for Send_<'_, T> {
    type Output = Result<(), Closed>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let me = &mut *self;
        let src: *mut T = &mut **me.value.as_mut().expect("not polled after it finished");
        let r = unsafe { poll_send(me.ctx, me.port, me.chan, cx, &mut me.key, &me.meta, src.cast()) };
        if r == Poll::Ready(Ok(())) {
            me.value = None;
        } // the channel owns it now
        r
    }
}
impl<T: Message> Drop for Send_<'_, T> {
    fn drop(&mut self) {
        if self.key != 0 {
            self.ctx.outputs[self.port][self.chan].cancel_send(&mut self.key);
        }
        if let Some(v) = self.value.take() {
            drop(ManuallyDrop::into_inner(v));
        }
    }
}

/// Sends one field to every channel of its port.
pub async fn send_field<T: Message + Clone>(
    ctx: &ModuleCtx,
    port: usize,
    meta: Meta,
    value: Option<T>,
) -> Result<(), Closed> {
    let (Some(value), n) = (value, ctx.outputs[port].len()) else {
        return Ok(());
    };
    if n == 0 {
        return Ok(());
    }
    for chan in 0..n - 1 {
        Send_ {
            ctx,
            port,
            chan,
            key: 0,
            meta,
            value: Some(ManuallyDrop::new(value.clone())),
        }
        .await?;
    }
    Send_ {
        ctx,
        port,
        chan: n - 1,
        key: 0,
        meta,
        value: Some(ManuallyDrop::new(value)),
    }
    .await
}

/// An output struct, whose fields `outputs!` connects to ports.
pub trait Outputs: Send + 'static {
    fn ports() -> Vec<(u32, PortDecl)>;
    fn send(self, ctx: &ModuleCtx, meta: Meta) -> impl Future<Output = Result<(), Closed>> + Send;
}
impl Outputs for () {
    fn ports() -> Vec<(u32, PortDecl)> {
        vec![]
    }
    async fn send(self, _: &ModuleCtx, _: Meta) -> Result<(), Closed> {
        Ok(())
    }
}
/// `field: Type => port`, or `field: [Type] => port` for an Option that sends nothing when it is empty.
/// A field that is left out doesn't compile.
#[macro_export]
macro_rules! outputs {
    ($s:ident { $($f:ident : $t:tt => $p:literal),* $(,)? }) => {
        impl $crate::module::Outputs for $s {
            fn ports() -> Vec<(u32, $crate::module::PortDecl)> { vec![$(($p, $crate::outputs!(@decl $t))),*] }
            async fn send(self, ctx: &$crate::module::ModuleCtx, meta: $crate::channel::Meta) -> Result<(), $crate::channel::Closed> {
                let $s { $($f),* } = self;
                $( $crate::module::send_field(ctx, ctx.position($p), meta, $crate::outputs!(@opt $t $f)).await?; )*
                Ok(())
            }
        }
    };
    (@decl [$t:ty]) => { $crate::module::PortDecl::of::<$t>() };
    (@decl $t:tt) => { $crate::module::PortDecl::of::<$t>() };
    (@opt [$t:ty] $f:ident) => { Option::<$t>::from($f) };
    (@opt $t:tt $f:ident) => { Option::<$t>::Some($f) };
}

/// Lets a handler return its output struct, or a Result with text as the error.
pub trait IntoOutcome {
    type Out: Outputs;
    fn outcome(self) -> Result<Self::Out, String>;
}
impl<O: Outputs> IntoOutcome for O {
    type Out = O;
    fn outcome(self) -> Result<O, String> {
        Ok(self)
    }
}
impl<O: Outputs> IntoOutcome for Result<O, String> {
    type Out = O;
    fn outcome(self) -> Result<O, String> {
        self
    }
}

/// One input's loop. A handler that fails or panics loses that message, and the next one is handled.
pub async fn handler_loop<H: Send, I: Input, R: IntoOutcome>(
    ctx: Arc<ModuleCtx>,
    mut port: InputPort,
    handler: Arc<std::sync::Mutex<H>>,
    call: impl for<'a> Fn(&mut H, I::Arg<'a>, i64) -> R + Send,
) {
    let mut slot = Box::new(MaybeUninit::<I::Storage>::uninit());
    while let Some(m) = fill::<I>(&mut port, &mut slot).await {
        let result = m.map_err(|()| "the text isn't UTF-8".to_owned()).and_then(|meta| {
            let arg = unsafe { I::take(&mut slot) }.ok_or("the text isn't UTF-8")?;
            let run = || {
                call(
                    &mut handler.lock().unwrap_or_else(|e| e.into_inner()),
                    arg,
                    meta.time_ns,
                )
                .outcome()
            };
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|p| {
                Err(p
                    .downcast_ref::<&str>()
                    .map_or("panic".into(), |s| format!("panic: {s}")))
            })?;
            Ok((out, meta))
        });
        match result {
            Ok((out, meta)) => {
                let _ = out.send(&ctx, meta).await;
            }
            Err(e) => (ctx.shared.hook)(&ctx.name, &e),
        }
        ctx.shared.counts.done();
    }
}

/// Connects a plain handler to the framework: `handler_module!(Gain, GainConfig, [on_sample: Own<Sample> => Scaled])`.
#[macro_export]
macro_rules! handler_module {
    ($h:ty, $c:ty, [$($method:ident : $input:ty => $out:ty),+ $(,)?]) => {{
        struct Wrap($h);
        impl $crate::module::Module for Wrap {
            fn tasks(self: Box<Self>, mut ctx: $crate::module::ModuleCtx) -> Vec<$crate::module::TaskFuture> {
                let mut ports = std::mem::take(&mut ctx.inputs).into_iter();
                let (ctx, handler) = (std::sync::Arc::new(ctx), std::sync::Arc::new(std::sync::Mutex::new(self.0)));
                vec![$(Box::pin($crate::module::handler_loop::<$h, $input, _>(ctx.clone(), ports.next().unwrap(), handler.clone(),
                    |h: &mut $h, a, _t| h.$method(a)))),+]
            }
        }
        let mut outputs = Vec::new();
        $(for p in <$out as $crate::module::Outputs>::ports() { if !outputs.iter().any(|(i, _)| *i == p.0) { outputs.push(p) } })+
        $crate::module::ModuleType {
            inputs: vec![$(<$input as $crate::module::Input>::DECL),+], outputs,
            make: Box::new(|json| {
                let config: $c = $crate::module::parse(json)?;
                Ok(Box::new(Wrap(<$h>::new(config)?)))
            }),
        }
    }};
}
pub fn parse<C: serde::de::DeserializeOwned>(json: &str) -> Result<C, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

/// A module with no inputs. It is an async function that emits when it wants to.
pub trait Source: Send + 'static {
    type Out: Outputs;
    type Config: serde::de::DeserializeOwned;
    fn new(config: Self::Config) -> Result<Self, String>
    where
        Self: Sized;
    fn run(self, cx: Emitter<Self::Out>) -> impl Future<Output = ()> + Send;
}
pub struct Emitter<O> {
    ctx: ModuleCtx,
    _o: PhantomData<fn(O)>,
}
impl<O: Outputs> Emitter<O> {
    pub fn new(ctx: ModuleCtx) -> Self {
        Emitter { ctx, _o: PhantomData }
    }
    /// Waits while a channel is full. Fails once the graph is stopping.
    pub async fn emit(&self, out: O) -> Result<(), Closed> {
        out.send(
            &self.ctx,
            Meta {
                time_ns: self.now(),
                ..Meta::default()
            },
        )
        .await
    }
    pub fn now(&self) -> i64 {
        self.ctx.shared.now()
    }
    /// Finishes when the graph is stopping. Every task is polled once at that moment.
    pub async fn stopped(&self) {
        std::future::poll_fn(|_| {
            if self.ctx.shared.stopping() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await
    }
    /// Returns false when the graph is stopping.
    pub async fn sleep_until(&self, due: i64) -> bool {
        struct S<'a>(&'a ModuleCtx, u64, i64);
        impl Drop for S<'_> {
            fn drop(&mut self) {
                self.0.shared.cancel_sleep(self.0.index, &mut self.1, self.2)
            }
        }
        let mut s = S(&self.ctx, 0, due);
        std::future::poll_fn(move |cx| s.0.shared.poll_sleep(cx, s.0.index, &mut s.1, s.2)).await
    }
}
pub fn source_module<S: Source>() -> ModuleType {
    struct Wrap<S>(S);
    impl<S: Source> Module for Wrap<S> {
        fn tasks(self: Box<Self>, ctx: ModuleCtx) -> Vec<TaskFuture> {
            vec![Box::pin(self.0.run(Emitter { ctx, _o: PhantomData }))]
        }
    }
    ModuleType {
        inputs: vec![],
        outputs: S::Out::ports(),
        make: Box::new(|json| Ok(Box::new(Wrap(S::new(parse(json)?)?)))),
    }
}
