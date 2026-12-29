#![allow(dead_code)]
use std::sync::{Arc, Mutex};
use tmrw::runtime::{Runtime, StopReport};

/// `chain("cpp.source {} > a:4 > rust.sink {\"until\":9} > stop")` style graphs, written as (modules, channel size).
pub fn chain(modules: &[(&str, &str)], size: usize, extra: &str) -> String {
    let n = modules.len();
    let channels: Vec<_> = (1..n)
        .map(|i| format!(r#"{{"name": "c{i}", "size": {size}}}"#))
        .collect();
    let list: Vec<_> = modules.iter().enumerate().map(|(i, (kind, config))| {
        let inputs = if i == 0 { String::new() } else { format!(r#", "inputs": ["c{i}"]"#) };
        let out = if i + 1 == n { "tmrw.stop".into() } else { format!("c{}", i + 1) };
        format!(r#"{{"name": "m{i} {kind}", "type": "{kind}", "config": {config}{inputs}, "outputs": {{"1": ["{out}"]}}}}"#)
    }).collect();
    format!(
        r#"{{{extra} "channels": [{}], "modules": [{}]}}"#,
        channels.join(","),
        list.join(",")
    )
}
pub type Log = Arc<Mutex<Vec<String>>>;
pub fn build(graph: &str) -> (Runtime, Log) {
    let log = Log::default();
    let l = log.clone();
    let hook = Arc::new(move |m: &str, e: &str| l.lock().unwrap().push(format!("{m}: {e}")));
    (
        Runtime::create(graph, &tmrw::registry(), hook).unwrap_or_else(|e| panic!("{e:#?}")),
        log,
    )
}
pub fn run(graph: &str) -> (StopReport, Vec<String>) {
    let (rt, log) = build(graph);
    let report = rt.run();
    let log = log.lock().unwrap().clone();
    (report, log)
}
pub fn errors(graph: &str) -> Vec<String> {
    Runtime::create(graph, &tmrw::registry(), Arc::new(|_: &str, _: &str| {}))
        .err()
        .expect("the graph is wrong")
}
