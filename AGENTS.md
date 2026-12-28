# Tomorrow Framework: guide for coding agents

A header-only C++23 framework, in namespace `tmrw`, for event-driven modules that exchange messages over Boost.Asio
channels.

## Build and test

```sh
cmake --workflow --preset default   # configure, build and test with the system compiler
cmake --workflow --preset gcc-14    # the same with GCC 14, or use clang-19
```

- The compiler must be GCC 14 or newer, or Clang 19 or newer with libstdc++ 14 or newer. Configuring stops with an
  explanation if it isn't. Ubuntu 24.04's default GCC 13 is too old.
- The presets need Ninja. The first configure downloads the dependencies from GitHub. Set `CPM_SOURCE_CACHE` to a
  directory to share the downloads between build directories.
- Output goes to `build/<preset>`, with programs in `build/<preset>/bin`.
- Run one test with `ctest --preset <preset> -R ConfigValidationTests`. `ctest` doesn't rebuild, so run
  `cmake --build --preset <preset>` first.
- Format the files you change with `clang-format -i`.

## Concepts

| Concept | What it is |
|---|---|
| Event | A struct that derives from `tmrw::Event<T>`. It names one input and its data type. |
| Handler | A class with a `process(Event)` overload for each event. This is where a module's logic goes. |
| Processor | `tmrw::AsioProcessor<Handler, tmrw::InputEvents<Events...>>`. Runs one coroutine per input. |
| Channel | `tmrw::Channel`, an Asio channel that carries a `GenericModuleData`: a trace context and a `std::any`. |
| Port | An `int` key in the map that a handler returns. Each port can feed several channels. |

## Add a module

Copy `examples/doubler/main.cpp`, which is complete and runs as a test.

1. Declare a struct for each input: `struct Number : tmrw::Event<int> {};`
2. Write the handler. Each `process(Event)` returns `std::map<int, std::any>`, from output port to value. Return an
   empty map to send nothing.
3. Declare the module, which inherits from the handler and from the processor.
4. Give it channels. `Channels::inputs` must have one channel per event, in the order of `InputEvents`.
5. Add a test under `test/`, and register it in `test/CMakeLists.txt`.

A handler can also take the trace context. It must then return both the outputs and the context to send:
`process(Event, tmrw::TraceContext) -> std::tuple<std::map<int, std::any>, tmrw::TraceContext>`.

## Mistakes the compiler doesn't catch

- **The wrong type on a channel is undefined behavior.** The value sent must have exactly the type that the receiving
  event declares. A `long` sent to an `Event<int>`, or a `const char*` sent to an `Event<std::string>`, may crash or
  produce garbage.
- **A value on a port with no channels disappears without an error.**
- **An exception that escapes `process` stops that input for good, without a report.** Handle errors inside the handler.
- **Channels aren't thread-safe.** Use each channel from one thread or strand.

## Check a graph config

```sh
build/<preset>/bin/tmrw validate examples/graph.json --json
build/<preset>/bin/tmrw schema
```

`validate` exits with 0 for a valid config, 1 for an invalid one, and 2 for wrong usage or an unreadable file. With
`--json` it prints `{"valid": ..., "errors": [{"code", "path", "message"}]}`. Match on `code`, because the wording of
`message` may change. In code, call `tmrw::load_config`.

Nothing runs a graph from a config yet: configs can be parsed and checked, but modules are still connected in C++.
A module's `config` is a string for now, so write `"config": ""` and not `"config": {}`.
`test/json_example.json` shows a planned format and doesn't parse today.

## Rules for changes to the framework

- Prefer compile-time checks to runtime checks. When a user can get a type wrong, add a `static_assert` that says how to
  fix it (see `handler_checks.hpp`) and a test for the message in `test/compile_fail/`.
- Report errors in new code by returning `std::expected`, not by throwing. The existing throws are due to be removed.
- Keep functions to at most 60 lines, a cyclomatic complexity of 6 and 5 parameters.
- Don't put a struct that glaze reads or writes in an anonymous namespace. Clang rejects it.
- Add new public headers to `src/include/tomorrow_framework.hpp`.
- Update this file when a change makes it wrong.
