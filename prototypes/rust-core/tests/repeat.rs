//! Exact repeats of a simulated run with modules of both languages.
mod common;
use common::*;
use std::collections::HashSet;

fn digests(runs: usize, threads: usize) -> HashSet<String> {
    let g = include_str!("../graphs/mixed.json").replacen('{', &format!("{{\"worker_threads\": {threads},"), 1);
    (0..runs)
        .map(|_| {
            let (r, log) = run(&g);
            assert!(log.is_empty() && r.discarded == 0, "{r:?} {log:?}");
            r.reason
        })
        .collect()
}
#[test]
fn one_worker_repeats_exactly() {
    let d = digests(1000, 1);
    println!("{d:?}");
    // Written down, so that other compilers, build types and processes must agree too.
    assert_eq!(d.into_iter().collect::<Vec<_>>(), ["digest 2bc51f43dd7ba109"]);
}
/// Shows that the check above can fail.
#[test]
fn three_workers_do_not() {
    let d = digests(100, 3);
    println!("{} different results in 100 runs", d.len());
    assert!(d.len() > 1);
}
