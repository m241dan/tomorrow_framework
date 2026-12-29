// The same small graphs on the C++ core that the design docs describe: Boost 1.93 concurrent_channel, one coroutine per
// input, a message counter on each send and receive, and plain handlers. Prints nanoseconds per message.
#include <atomic>
#include <boost/asio.hpp>
#include <boost/asio/concurrent_channel.hpp>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <thread>
#include <vector>

namespace asio = boost::asio;
using boost::system::error_code;

struct Meta {
    std::int64_t time_ns = 0;
    std::uint64_t request_id = 0;
    std::uint64_t trace_id[2] = {};
    std::uint64_t span_id = 0;
};
struct Sample {
    std::uint64_t seq = 0;
    double value = 0;
};
struct Reading {
    std::uint64_t seq = 0;
    std::string sensor;
    std::vector<double> values;
};
template<class T>
struct Message {
    T value;
    Meta meta;
};
template<class T>
using Channel = asio::concurrent_channel<void(error_code, Message<T>)>;

struct alignas(64) Pair {
    std::atomic<std::uint64_t> sent{0}, done{0};
};
static Pair counts[4];
static thread_local int worker = 0;

// Boost queues a completion for every operation that goes through co_await, even when the channel has room.
// With try_first, a send or receive that can finish at once does so without that, as the Rust core does.
static bool try_first = false;
static thread_local unsigned budget = 256;
static auto may_try() -> bool
{
    if (!try_first)
        return false;
    if (budget-- != 0)
        return true;
    budget = 256;
    return false;
}

// Written out in each loop instead of in a helper coroutine, which would add a second frame to every operation.
#define SEND(ok, chan, message)                                                                                       \
    counts[worker].sent.fetch_add(1);                                                                                 \
    bool ok = may_try() && (chan).try_send(error_code{}, std::move(message));                                         \
    if (!ok)                                                                                                          \
    {                                                                                                                 \
        auto [e] = co_await (chan).async_send(error_code{}, std::move(message), asio::as_tuple(asio::use_awaitable)); \
        ok = !e;                                                                                                      \
    }
#define RECEIVE(ok, chan, message)                                                          \
    bool ok = may_try() && (chan).try_receive([&](error_code e, auto got) {                 \
        closed = bool(e);                                                                   \
        message = std::move(got);                                                           \
    });                                                                                     \
    if (!ok)                                                                                \
    {                                                                                       \
        auto [e, got] = co_await (chan).async_receive(asio::as_tuple(asio::use_awaitable)); \
        closed = bool(e);                                                                   \
        message = std::move(got);                                                           \
    }

static std::size_t list_size = 8;
template<class T>
auto make(std::uint64_t i) -> T
{
    if constexpr (std::is_same_v<T, Sample>)
        return {i, double(i)};
    else
        return {i, "temperature/outside/north", std::vector<double>(list_size, double(i % 10))};
}
template<class T>
auto source(Channel<T>& out, std::uint64_t n) -> asio::awaitable<void>
{
    for (std::uint64_t i = 1; i <= n; ++i)
    {
        Message<T> m{make<T>(i), Meta{std::chrono::steady_clock::now().time_since_epoch().count()}}; // the time stamp
        SEND(ok, out, m)
        if (!ok)
            co_return;
    }
    out.close();
}
static auto relay(Channel<Sample>& in, Channel<Sample>& out) -> asio::awaitable<void>
{
    Message<Sample> m;
    bool closed = false;
    for (;;)
    {
        RECEIVE(got, in, m)
        if (closed)
            break;
        m.value.value += 1;
        SEND(sent, out, m)
        counts[worker].done.fetch_add(1);
    }
    out.close();
}
static double total = 0;
static bool home_is_reader = false; // which context a channel is made with
static std::vector<asio::executor_work_guard<asio::io_context::executor_type>> guards;
template<class T>
auto sink(Channel<T>& in) -> asio::awaitable<void>
{
    Message<T> m;
    double sum = 0;
    bool closed = false;
    for (;;)
    {
        RECEIVE(got, in, m)
        if (closed)
            break;
        if constexpr (std::is_same_v<T, Sample>)
            sum += m.value.value;
        else
            sum += double(m.value.sensor.size()) + m.value.values.back();
        counts[worker].done.fetch_add(1);
    }
    total = sum;
    guards.clear(); // the runtime keeps every worker alive until the graph has stopped
}

template<class T>
auto run(int relays, std::size_t size, int threads, std::uint64_t n) -> double
{
    std::vector<std::unique_ptr<asio::io_context>> io;
    for (int i = 0; i < threads; ++i)
    {
        io.push_back(std::make_unique<asio::io_context>(1));
        guards.push_back(asio::make_work_guard(*io.back()));
    }
    std::vector<std::unique_ptr<Channel<T>>> ch;
    for (int i = 0; i <= relays; ++i)
        ch.push_back(std::make_unique<Channel<T>>(*io[home_is_reader ? (i + 1) % threads : 0], size));
    asio::co_spawn(*io[0], source<T>(*ch[0], n), asio::detached);
    if constexpr (std::is_same_v<T, Sample>)
        for (int i = 0; i < relays; ++i)
            asio::co_spawn(*io[(i + 1) % threads], relay(*ch[i], *ch[i + 1]), asio::detached);
    asio::co_spawn(*io[(relays + 1) % threads], sink<T>(*ch[relays]), asio::detached);
    const auto start = std::chrono::steady_clock::now();
    std::vector<std::jthread> others;
    for (int i = 1; i < threads; ++i)
        others.emplace_back([&, i] { worker = i; io[i]->run(); });
    io[0]->run();
    others.clear();
    return std::chrono::duration<double, std::nano>(std::chrono::steady_clock::now() - start).count() / double(n);
}

int main(int argc, char** argv)
{
    // kind relays size threads n list_size try_first
    if (argc < 8)
        return 2;
    home_is_reader = argc > 8;
    list_size = std::stoul(argv[6]);
    try_first = std::strcmp(argv[7], "1") == 0;
    const auto n = std::stoull(argv[5]);
    const double ns = std::strcmp(argv[1], "sample") == 0 ? run<Sample>(std::stoi(argv[2]), std::stoul(argv[3]), std::stoi(argv[4]), n) : run<Reading>(0, std::stoul(argv[3]), std::stoi(argv[4]), n);
    std::printf("%.1f %f\n", ns, total);
}
