# Prototype: a Rust core that runs C++ and Rust modules

Throwaway code, built to decide whether the framework's core should be written in Rust. Nothing outside this folder
uses it, and it uses nothing outside this folder.

One JSON config wires modules of both languages together. `graphs/mixed.json` has timers, handlers and an ending in
both. The two C++ handlers from the Config and Time design docs are in `cpp/modules/handlers.hpp`.

## Run it

Needs Rust (tried with 1.100.1), GCC 14 (or `CXX=clang++-19`) and git.

```sh
./setup.sh                              # gets glaze
cargo run -- graphs/mixed.json          # one simulated run, the same result every time
cargo test                              # about 40 seconds
cargo test --release                    # the same, faster
```

Speed, against a small C++ core built the way the design docs describe:

```sh
cargo build --release
baseline-asio/build.sh <folder of the unpacked boost-1.93.0-cmake release>
./bench.sh
```

A C++ program with its own `main`:

```sh
g++-14 -std=c++26 cpp/main/main.cpp -Wl,--whole-archive target/release/libtmrw.a -Wl,--no-whole-archive -o build/cpp-main
```

Memory and race checks (`address`, or `thread` with `-Zbuild-std` and the `rust-src` component):

```sh
RUSTC_BOOTSTRAP=1 CXX=clang++-19 TMRW_CXX_SANITIZE=address RUSTFLAGS=-Zsanitizer=address \
  cargo test --target x86_64-unknown-linux-gnu --target-dir target-address
```

The thread check reports races inside tokio in `tests/tokio.rs`. `tests/control.rs` uses tokio alone and gets the same
reports, so they don't come from this code.

## Where things are

| File | What it does |
|---|---|
| `messages.json`, `build.rs` | One definition of each message that crosses languages, and the generator for both |
| `src/channel.rs` | Bounded channel that waits when full, and holds values of either language |
| `src/runtime.rs` | Builds a graph, runs it on worker threads, moves simulated time, stops it |
| `src/module.rs` | What a Rust module looks like |
| `src/ffi.rs` | The boundary: polls each C++ coroutine as if it were a Rust future |
| `cpp/tmrw/` | The C++ side: coroutines, ports, registration |
| `tests/stop.rs` | Stops while C++ coroutines wait for room, for the clock, for another thread, or for ever |

## Left out

Overflow policies other than waiting, send timeouts, sharing one large value between channels, request ids, real-time
speeds, pausing, tracing and transports.
