//! Runs a graph from a JSON file: `tmrw-rust-core graphs/mixed.json`
use std::sync::Arc;
fn main() {
    let path = std::env::args().nth(1).expect("the path of a graph");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let hook = Arc::new(|module: &str, error: &str| eprintln!("{module}: {error}"));
    match tmrw::runtime::Runtime::create(&text, &tmrw::registry(), hook) {
        Ok(rt) => println!("{:?}", rt.run()),
        Err(errors) => {
            for e in errors {
                eprintln!("{e}");
            }
            std::process::exit(1)
        }
    }
}
