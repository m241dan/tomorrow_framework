// Async C++ modules: coroutines that wait for room in a channel, for the clock and for other threads.
#include "handlers.hpp"
#include "messages_wire.hpp"
#include "tmrw/module.hpp"
#include <atomic>
#include <thread>

using tmrw::Co, tmrw::OutputPorts, tmrw::Port, tmrw::Source, tmrw::SourceModule;
using namespace std::chrono_literals;

/// Counts objects that live inside coroutines, so that the tests can see that a stop destroys them.
static std::atomic<int> guards_alive{0};
extern "C" auto tmrw_test_guards() noexcept -> int
{
    return guards_alive.load();
}
static std::atomic<std::uint64_t> emitted{0};
extern "C" auto tmrw_test_emitted() noexcept -> std::uint64_t
{
    return emitted.exchange(0);
}
struct Guard {
    std::string text = "something on the heap, so that a leak or a double free is noticed";
    Guard()
    {
        ++guards_alive;
    }
    Guard(const Guard&) = delete;
    auto operator=(const Guard&) -> Guard& = delete;
    ~Guard()
    {
        --guards_alive;
    }
};

struct SourceConfig {
    std::uint64_t count = 0; // 0 is endless
    std::uint64_t values = 8;
};
using SamplePorts = OutputPorts<Port<1, &SampleOut::sample>>;

/// Sends as fast as the channel lets it.
struct FastSource {
    using Config_t = SourceConfig;
    SourceConfig config;
    explicit FastSource(SourceConfig c)
        : config{c}
    {
    }
    auto run(Source<SamplePorts> out) -> Co<>
    {
        const Guard guard;
        std::uint64_t i = 1;
        for (; config.count == 0 || i <= config.count; ++i)
            if (!co_await out.emit(SampleOut{{i, double(i)}}))
                break;
        emitted += i - 1;
    }
};
using FastSourceModule = SourceModule<FastSource, SamplePorts>;
TMRW_REGISTER_MODULE(FastSourceModule, "cpp.source");

using ReadingPorts = OutputPorts<Port<1, &ReadingOut::reading>>;
struct ReadingSource {
    using Config_t = SourceConfig;
    SourceConfig config;
    explicit ReadingSource(SourceConfig c)
        : config{c}
    {
    }
    auto run(Source<ReadingPorts> out) -> Co<>
    {
        for (std::uint64_t i = 1; config.count == 0 || i <= config.count; ++i)
        {
            Reading r{i, "temperature/outside/north", std::vector<double>(config.values, double(i % 10))};
            if (!co_await out.emit(ReadingOut{std::move(r)}))
                co_return;
        }
    }
};
using ReadingSourceModule = SourceModule<ReadingSource, ReadingPorts>;
TMRW_REGISTER_MODULE(ReadingSourceModule, "cpp.reading_source");

/// Text that Rust's String can't hold.
struct BadText {
    static auto run(Source<ReadingPorts> out) -> Co<>
    {
        for (const char* text : {"good", "\xff\xfe", "good"})
            if (!co_await out.emit(ReadingOut{{1, text, {1.0}}}))
                co_return;
    }
};
using BadTextModule = SourceModule<BadText, ReadingPorts>;
TMRW_REGISTER_MODULE(BadTextModule, "cpp.bad_text");

struct PeriodConfig {
    double period_ms = 1;
};
struct TickOut {
    std::uint64_t tick;
};
using TickPorts = OutputPorts<Port<1, &TickOut::tick>>;
struct Timer {
    using Config_t = PeriodConfig;
    PeriodConfig config;
    explicit Timer(PeriodConfig c)
        : config{c}
    {
    }
    auto run(Source<TickPorts> out) -> Co<>
    {
        const Guard guard;
        const auto start = out.now();
        const std::chrono::nanoseconds period{std::int64_t(config.period_ms * 1e6)};
        for (std::uint64_t n = 1;; ++n)
        {
            if (!co_await out.sleep_until(start + n * period))
                co_return;
            if (!co_await out.emit(TickOut{n}))
                co_return;
        }
    }
};
using TimerModule = SourceModule<Timer, TickPorts>;
TMRW_REGISTER_MODULE(TimerModule, "cpp.timer");

/// Gets each value from another thread through a callback, two coroutines deep.
struct Threaded {
    using Config_t = PeriodConfig;
    PeriodConfig config;
    explicit Threaded(PeriodConfig c)
        : config{c}
    {
    }
    static auto fetch(const Source<SamplePorts>& out, std::uint64_t n, double ms) -> Co<std::optional<double>>
    {
        const Guard guard;
        co_return co_await out.call_async<double>([n, ms](auto done) {
            std::thread{[n, ms, done] {
                std::this_thread::sleep_for(std::chrono::duration<double, std::milli>{ms});
                done(double(n));
            }}.detach();
        });
    }
    auto run(Source<SamplePorts> out) -> Co<>
    {
        const Guard guard;
        for (std::uint64_t n = 1;; ++n)
        {
            const auto value = co_await fetch(out, n, config.period_ms);
            if (!value || !co_await out.emit(SampleOut{{n, *value}}))
                co_return;
        }
    }
};
using ThreadedModule = SourceModule<Threaded, SamplePorts>;
TMRW_REGISTER_MODULE(ThreadedModule, "cpp.threaded");

/// Ignores that the graph is stopping, and tries again for ever.
struct Stubborn {
    static auto run(Source<SamplePorts> out) -> Co<>
    {
        const Guard guard;
        for (;;)
            static_cast<void>(co_await out.emit(SampleOut{{1, 1.0}}));
    }
};
using StubbornModule = SourceModule<Stubborn, SamplePorts>;
TMRW_REGISTER_MODULE(StubbornModule, "cpp.stubborn");

/// A handler can't wait, so this is a module that takes no notice of anything: it waits for an answer that never comes.
struct NeverOp final : tmrw::PollOp {
    auto poll(void*) -> bool override
    {
        return false;
    }
    static auto result() -> int
    {
        return 0;
    }
};
struct Never {
    static auto make_op() -> NeverOp
    {
        return {};
    }
};
struct Stuck {
    static auto run(Source<SamplePorts>) -> Co<>
    {
        const Guard guard;
        static_cast<void>(co_await Never{});
    }
};
using StuckModule = SourceModule<Stuck, SamplePorts>;
TMRW_REGISTER_MODULE(StuckModule, "cpp.stuck");
