//! Prints nanoseconds per message: `bench <source> <middle modules, comma separated or -> <sink> <size> <threads> <n> <list size>`
use std::{sync::Arc, time::Instant};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [source, middle, sink, size, threads, n, values] = &a[..] else {
        panic!("7 arguments")
    };
    let middle: Vec<_> = middle.split(',').filter(|m| *m != "-").collect();
    let mut channels = vec![];
    let mut modules = vec![format!(
        r#"{{"name":"source","type":"{source}","config":{{"count":{n},"values":{values}}},"outputs":{{"1":["c0"]}}}}"#
    )];
    channels.push(format!(r#"{{"name":"c0","size":{size}}}"#));
    for (i, m) in middle.iter().enumerate() {
        channels.push(format!(r#"{{"name":"c{}","size":{size}}}"#, i + 1));
        modules.push(format!(
            r#"{{"name":"m{i}","type":"{m}","inputs":["c{i}"],"outputs":{{"1":["c{}"]}}}}"#,
            i + 1
        ));
    }
    modules.push(format!(r#"{{"name":"sink","type":"{sink}","config":{{"until":{n}}},"inputs":["c{}"],"outputs":{{"1":["tmrw.stop"]}}}}"#, middle.len()));
    let g = format!(
        r#"{{"worker_threads":{threads},"channels":[{}],"modules":[{}]}}"#,
        channels.join(","),
        modules.join(",")
    );
    let rt =
        tmrw::runtime::Runtime::create(&g, &tmrw::registry(), Arc::new(|m: &str, e: &str| panic!("{m}: {e}"))).unwrap();
    let start = Instant::now();
    let r = rt.run();
    println!(
        "{:.1} {}",
        start.elapsed().as_nanos() as f64 / n.parse::<f64>().unwrap(),
        r.reason
    );
}
