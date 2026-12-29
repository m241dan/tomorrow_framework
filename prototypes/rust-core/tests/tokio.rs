//! A Rust module that uses tokio's network types, feeding a C++ module.
mod common;
use common::*;
use std::{
    future::Future,
    io::Write,
    pin::pin,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tmrw::{
    module::{Emitter, Source, source_module},
    modules::SampleOut,
    runtime::Runtime,
    types::Sample,
};
use tokio::{io::AsyncReadExt, net::TcpListener, runtime::Handle};

static TOKIO: OnceLock<(Handle, std::net::SocketAddr)> = OnceLock::new();
struct Server(std::net::TcpListener);
impl Source for Server {
    type Out = SampleOut;
    type Config = tmrw::modules::NoConfig;
    fn new(_: Self::Config) -> Result<Self, String> {
        Err("made below".into())
    }
    async fn run(self, cx: Emitter<SampleOut>) {
        let handle = TOKIO.get().unwrap().0.clone();
        let mut work = pin!(async {
            let listener = TcpListener::from_std(self.0).unwrap();
            let (mut socket, _) = listener.accept().await.unwrap();
            while let Ok(seq) = socket.read_u64().await {
                if cx
                    .emit(SampleOut {
                        sample: Sample { seq, value: seq as f64 },
                    })
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
        let mut stopped = pin!(cx.stopped());
        // The framework's own executor polls this. tokio's thread only watches the socket.
        std::future::poll_fn(|c| {
            let _tokio = handle.enter();
            if work.as_mut().poll(c).is_ready() {
                return std::task::Poll::Ready(());
            }
            stopped.as_mut().poll(c)
        })
        .await
    }
}

#[test]
fn a_tokio_socket_feeds_a_cpp_module() {
    let io = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    TOKIO.set((io.handle().clone(), addr)).unwrap();
    std::thread::spawn(move || io.block_on(std::future::pending::<()>()));

    let mut kind = source_module::<Server>();
    kind.make = Box::new(move |_| {
        struct M(Server);
        impl tmrw::module::Module for M {
            fn tasks(self: Box<Self>, ctx: tmrw::module::ModuleCtx) -> Vec<tmrw::module::TaskFuture> {
                vec![Box::pin(self.0.run(Emitter::new(ctx)))]
            }
        }
        Ok(Box::new(M(Server(listener.try_clone().unwrap()))))
    });
    let mut registry = tmrw::registry();
    registry.add("test.server", kind).unwrap();
    let g = chain(
        &[
            ("test.server", "{}"),
            ("cpp.relay", "{}"),
            ("rust.sink", r#"{"until": 100}"#),
        ],
        2,
        "",
    );
    let rt = Runtime::create(&g, &registry, Arc::new(|m: &str, e: &str| panic!("{m} {e}"))).unwrap();
    // The client keeps its connection open, so the server is still waiting on the socket when the graph stops.
    let client = std::thread::spawn(move || {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        for i in 1..=100u64 {
            s.write_all(&i.to_be_bytes()).unwrap();
        }
        std::thread::sleep(Duration::from_millis(300));
    });
    let r = rt.run();
    assert_eq!(r.reason, "sum 5150");
    assert!(
        r.abandoned.is_empty() && r.stop_took < Duration::from_millis(200),
        "{r:?}"
    );
    client.join().unwrap();
}
