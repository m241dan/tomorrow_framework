pub mod channel;
pub mod config;
pub mod ffi;
pub mod module;
pub mod modules;
pub mod runtime;
pub mod types;

/// Every module in the program, from both languages.
pub fn registry() -> module::Registry {
    let mut r = module::Registry::default();
    ffi::add_cpp_modules(&mut r).expect("C++ modules have different names");
    modules::register(&mut r).expect("Rust modules have different names");
    r
}

/// Lets a C++ program with its own `main` run a graph. Returns 0 after a stop and 1 for a bad config.
/// # Safety
/// `json` points to `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tmrw_run(json: *const u8, len: usize) -> i32 {
    let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(json, len) });
    let hook = std::sync::Arc::new(|m: &str, e: &str| eprintln!("{m}: {e}"));
    match runtime::Runtime::create(&text, &registry(), hook) {
        Ok(rt) => {
            println!("{:?}", rt.run());
            0
        }
        Err(errors) => {
            for e in errors {
                eprintln!("{e}");
            }
            1
        }
    }
}
