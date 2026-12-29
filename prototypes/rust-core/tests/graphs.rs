mod common;
use common::*;

const N: &str = r#"{"until": 1000}"#;

#[test]
fn messages_cross_both_ways() {
    for threads in 1..=3 {
        for size in [1, 7] {
            for (a, b, c, d) in [("cpp", "rust", "cpp", "rust"), ("rust", "cpp", "rust", "cpp")] {
                let g = chain(
                    &[
                        (&format!("{a}.source"), r#"{"count": 1000}"#),
                        (&format!("{b}.relay"), "{}"),
                        (&format!("{c}.relay"), "{}"),
                        (&format!("{d}.sink"), N),
                    ],
                    size,
                    &format!(r#""worker_threads": {threads},"#),
                );
                let (r, log) = run(&g);
                assert_eq!(r.reason, "sum 502500"); // 1 + ... + 1000, and 2 for each message
                assert!(
                    log.is_empty() && r.discarded == 0 && r.abandoned.is_empty(),
                    "{log:?} {r:?}"
                );
            }
        }
    }
}

#[test]
fn strings_and_lists_cross_by_copy_and_in_place() {
    for a in ["cpp", "rust"] {
        for b in ["cpp", "rust"] {
            for how in ["", "_view"] {
                let (r, log) = run(&chain(
                    &[
                        (&format!("{a}.reading_source"), r#"{"count": 1000}"#),
                        (&format!("{b}.reading{how}_sink"), N),
                    ],
                    3,
                    "",
                ));
                assert_eq!((r.reason.as_str(), log.len()), ("sum 29500", 0), "{a} {b} {how}");
            }
        }
    }
}

#[test]
fn a_failing_handler_loses_one_message() {
    for lang in ["cpp", "rust"] {
        let (r, log) = run(&chain(
            &[
                ("cpp.source", r#"{"count": 12}"#),
                (&format!("{lang}.flaky"), "{}"),
                ("rust.sink", r#"{"until": 8}"#),
            ],
            2,
            "",
        ));
        assert_eq!(r.reason, "sum 52"); // 78 without 2, 5, 8 and 11
        assert_eq!(log.len(), 4, "{log:?}");
        assert!(
            log[0].contains("seq 2")
                && log[1].contains(if lang == "cpp" {
                    "exception: seq 5"
                } else {
                    "panic: seq"
                }),
            "{log:?}"
        );
    }
}

#[test]
fn a_type_only_cpp_knows_is_moved_properly() {
    let (r, log) = run(&chain(
        &[
            ("rust.source", r#"{"count": 1000}"#),
            ("cpp.to_local", "{}"),
            ("cpp.from_local", "{}"),
            ("rust.sink", N),
        ],
        5,
        "",
    ));
    assert!(r.reason.starts_with("sum ") && log.is_empty(), "{r:?} {log:?}");
}

#[test]
fn text_that_rust_cant_hold_is_reported() {
    for how in ["", "_view"] {
        let (r, log) = run(&chain(
            &[
                ("cpp.bad_text", "{}"),
                (&format!("rust.reading{how}_sink"), r#"{"until": 2}"#),
            ],
            5,
            "",
        ));
        assert_eq!(r.reason, "sum 10");
        assert!(log.len() == 1 && log[0].contains("UTF-8"), "{log:?}");
    }
}

#[test]
fn every_mistake_is_reported_before_anything_starts() {
    let e = errors(&chain(
        &[
            ("rust.timer", r#"{"period_ms": -1}"#),
            ("cpp.gain", r#"{"gain": -2}"#),
            ("cpp.gain", r#"{"gian": 2}"#),
            ("nobody", "{}"),
        ],
        1,
        "",
    ));
    println!("{e:#?}");
    assert_eq!(e.len(), 4);
    for (e, part) in e.iter().zip([
        "/period_ms: must be above 0",
        "/gain: gain must be above 0",
        "unknown_key",
        "unknown_module_type",
    ]) {
        assert!(e.contains(part), "{e}");
    }
}

#[test]
fn a_type_mismatch_between_languages_is_found_at_startup() {
    let e = errors(&chain(
        &[("cpp.reading_source", "{}"), ("rust.relay", "{}"), ("cpp.sink", N)],
        1,
        "",
    ));
    assert_eq!(
        e,
        [r#"type_mismatch: channel "c1": "m0 cpp.reading_source" writes "Reading" but "m1 rust.relay" reads "Sample""#]
    );
}
