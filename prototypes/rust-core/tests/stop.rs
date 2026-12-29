//! Stopping while a C++ coroutine is waiting. One test at a time, because they count objects in the whole program.
mod common;
use common::*;
use std::{
    sync::{Mutex, MutexGuard, atomic::Ordering::SeqCst},
    time::Duration,
};
use tmrw::runtime::StopReport;

unsafe extern "C" {
    safe fn tmrw_test_guards() -> i32;
    safe fn tmrw_test_emitted() -> u64;
}
static ONE: Mutex<()> = Mutex::new(());
fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stops the graph from another thread after a while. Then every C++ object must be gone.
fn stop_after(graph: &str, wait: Duration) -> StopReport {
    let (rt, _) = build(graph);
    let stop = rt.stop_handle();
    let t = std::thread::spawn(move || {
        std::thread::sleep(wait);
        stop.request_stop("test")
    });
    let r = rt.run();
    t.join().unwrap();
    assert_eq!(tmrw_test_guards(), 0, "a C++ object outlived its coroutine");
    assert_eq!(r.reason, "test");
    r
}
const ENDLESS: &str = r#"{"until": 0}"#;

#[test]
fn waiting_for_room_loses_nothing() {
    let _one = alone();
    for i in 0..200 {
        tmrw_test_emitted();
        tmrw::modules::HANDLED.store(0, SeqCst);
        let threads = format!(r#""worker_threads": {},"#, 1 + i % 3);
        let r = stop_after(
            &chain(
                &[
                    ("cpp.source", "{}"),
                    ("cpp.relay", "{}"),
                    ("rust.relay", "{}"),
                    ("rust.sink", ENDLESS),
                ],
                1 + i % 5,
                &threads,
            ),
            Duration::from_micros(i as u64 * 10),
        );
        assert!(r.discarded == 0 && r.abandoned.is_empty(), "{r:?}");
        assert_eq!(tmrw_test_emitted(), tmrw::modules::HANDLED.load(SeqCst));
    }
}

#[test]
fn waiting_for_the_clock_ends_at_once() {
    let _one = alone();
    let r = stop_after(
        &chain(
            &[
                ("cpp.timer", r#"{"period_ms": 3600000}"#),
                ("rust.burst", "{}"),
                ("cpp.sink", ENDLESS),
            ],
            1,
            "",
        ),
        Duration::from_millis(5),
    );
    println!("asleep for an hour: {:?}", r.stop_took);
    assert!(
        r.abandoned.is_empty() && r.stop_took < Duration::from_millis(500),
        "{r:?}"
    );
}

#[test]
fn waiting_for_another_thread_ends_at_once() {
    let _one = alone();
    // The answers arrive while the graph stops, or after it is gone.
    for i in 0..200 {
        let r = stop_after(
            &chain(
                &[
                    ("cpp.threaded", r#"{"period_ms": 0.3}"#),
                    ("rust.relay", "{}"),
                    ("cpp.sink", ENDLESS),
                ],
                1,
                "",
            ),
            Duration::from_micros(i * 7),
        );
        assert!(r.discarded == 0 && r.abandoned.is_empty(), "{r:?}");
    }
    let r = stop_after(
        &chain(
            &[
                ("cpp.threaded", r#"{"period_ms": 100}"#),
                ("rust.relay", "{}"),
                ("cpp.sink", ENDLESS),
            ],
            1,
            "",
        ),
        Duration::from_millis(5),
    );
    println!("waiting for a callback: {:?}", r.stop_took);
    assert!(r.stop_took < Duration::from_millis(80), "{r:?}");
    std::thread::sleep(Duration::from_millis(150)); // let the last callback arrive
}

#[test]
fn coroutines_that_never_finish_are_destroyed_at_the_deadline() {
    let _one = alone();
    for kind in ["cpp.stuck", "cpp.stubborn"] {
        for threads in 1..=2 {
            let r = stop_after(
                &chain(
                    &[(kind, "{}"), ("rust.relay", "{}"), ("cpp.sink", ENDLESS)],
                    1,
                    &format!(r#""shutdown_timeout_ms": 100, "worker_threads": {threads},"#),
                ),
                Duration::from_millis(5),
            );
            println!("{kind}: {r:?}");
            assert_eq!(r.abandoned, [format!("m0 {kind}")]);
            assert!(r.stop_took < Duration::from_millis(600), "{r:?}");
        }
    }
}

#[test]
fn a_loop_that_blocks_itself_stops_at_the_deadline() {
    let _one = alone();
    let g = r#"{"shutdown_timeout_ms": 100, "channels": [{"name": "loop", "size": 4}], "modules": [
        {"name": "start", "type": "cpp.source", "config": {"count": 1}, "outputs": {"1": ["loop"]}},
        {"name": "doubling", "type": "cpp.relay", "inputs": ["loop"], "outputs": {"1": ["loop", "loop"]}}]}"#;
    let r = stop_after(g, Duration::from_millis(5));
    println!("{r:?}");
    assert!(r.discarded == 5 && r.abandoned.is_empty(), "{r:?}"); // four queued and the one being handled
}
