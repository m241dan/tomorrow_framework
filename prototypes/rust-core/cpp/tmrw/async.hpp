// Coroutines that a Rust executor can poll, and the things they can wait for.
#pragma once
#include <chrono>
#include <coroutine>
#include <cstdint>
#include <exception>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <utility>

namespace tmrw {

struct Ctx; // CppCtx in src/ffi.rs
struct Meta {
    std::int64_t time_ns = 0;
    std::uint64_t request_id = 0;
    std::uint64_t trace_id[2] = {};
    std::uint64_t span_id = 0;
};
enum class Status : int
{
    pending,
    ready,
    closed,
    unreadable
};
using Time = std::chrono::sys_time<std::chrono::nanoseconds>;

extern "C" {
void tmrw_error_text(void* out, const char* text, std::size_t len) noexcept;
auto tmrw_recv(const Ctx*, std::size_t input, void* cx, void* dst, Meta*) noexcept -> Status;
void tmrw_recv_cancel(const Ctx*, std::size_t input) noexcept;
auto tmrw_send(const Ctx*, std::size_t port, std::size_t chan, void* cx, std::uint64_t* key, const Meta*, void* src) noexcept -> Status;
void tmrw_send_cancel(const Ctx*, std::size_t port, std::size_t chan, std::uint64_t* key) noexcept;
auto tmrw_fan_out(const Ctx*, std::size_t port) noexcept -> std::size_t;
void tmrw_done(const Ctx*) noexcept;
auto tmrw_now(const Ctx*) noexcept -> std::int64_t;
/// Ready while the graph runs, closed when it is stopping, pending when the coroutine must let others run.
auto tmrw_stopping(const Ctx*, void* cx) noexcept -> Status;
auto tmrw_sleep(const Ctx*, void* cx, std::uint64_t* key, std::int64_t due) noexcept -> Status;
void tmrw_sleep_cancel(const Ctx*, std::uint64_t* key, std::int64_t due) noexcept;
void tmrw_report(const Ctx*, const char* text, std::size_t len) noexcept;
auto tmrw_waker_new(void* cx) noexcept -> void*;
void tmrw_waker_end(void* waker, bool wake) noexcept;
}

/// Something a coroutine waits for. The core asks it again each time the coroutine is woken.
struct PollOp {
    virtual auto poll(void* cx) -> bool = 0;
    PollOp() = default;
    PollOp(const PollOp&) = delete;
    auto operator=(const PollOp&) -> PollOp& = delete;

protected:
    ~PollOp() = default;
};

/// One coroutine that the core knows about, however deeply it calls others.
struct Root {
    void* cx = nullptr;
    PollOp* waiting_for = nullptr;
    std::coroutine_handle<> resume_at;
};

template<class T>
class Co;

struct PromiseBase {
    Root* root = nullptr;
    std::coroutine_handle<> caller;
    std::exception_ptr error;

    static auto initial_suspend() noexcept -> std::suspend_always
    {
        return {};
    }
    struct Final {
        static auto await_ready() noexcept -> bool
        {
            return false;
        }
        template<class P>
        static auto await_suspend(std::coroutine_handle<P> h) noexcept -> std::coroutine_handle<>
        {
            const auto caller = h.promise().caller;
            return caller ? caller : std::noop_coroutine();
        }
        static void await_resume() noexcept
        {
        }
    };
    static auto final_suspend() noexcept -> Final
    {
        return {};
    }
    void unhandled_exception() noexcept
    {
        error = std::current_exception();
    }

    template<class Op>
    struct OpAwaiter {
        Op op;
        Root* root;
        auto await_ready() -> bool
        {
            return op.poll(root->cx);
        }
        void await_suspend(std::coroutine_handle<> h) noexcept
        {
            root->waiting_for = &op;
            root->resume_at = h;
        }
        [[nodiscard]] auto await_resume() -> decltype(auto)
        {
            return op.result();
        }
    };
    /// Only the framework's own operations and other Co functions can be awaited.
    template<class A>
    auto await_transform(A&& a)
    {
        if constexpr (requires { a.make_op(); })
        {
            using Op = decltype(a.make_op());
            return OpAwaiter<Op>{a.make_op(), root};
        }
        else
        {
            static_assert(requires { std::forward<A>(a).start_in(root); }, "co_await works on emit, sleep_until, call_async and other tmrw::Co functions. "
                                                                           "Wrap anything else with tmrw::call_async.");
            return std::forward<A>(a).start_in(root);
        }
    }
};

template<class T>
struct Promise : PromiseBase {
    std::optional<T> value;
    auto get_return_object() -> Co<T>;
    template<class U>
    void return_value(U&& v)
    {
        value.emplace(std::forward<U>(v));
    }
};
template<>
struct Promise<void> : PromiseBase {
    auto get_return_object() -> Co<void>;
    static void return_void()
    {
    }
};

/// A coroutine that belongs to whoever holds it. Destroying it destroys everything it was doing.
template<class T = void>
class [[nodiscard]] Co
{
public:
    using promise_type = Promise<T>;
    using Handle = std::coroutine_handle<promise_type>;
    explicit Co(Handle h)
        : h_{h}
    {
    }
    Co(Co&& o) noexcept
        : h_{std::exchange(o.h_, {})}
    {
    }
    auto operator=(Co&& o) noexcept -> Co&
    {
        std::swap(h_, o.h_);
        return *this;
    }
    ~Co()
    {
        if (h_)
            h_.destroy();
    }

    struct Awaiter {
        Handle h;
        static auto await_ready() noexcept -> bool
        {
            return false;
        }
        auto await_suspend(std::coroutine_handle<> caller) noexcept -> std::coroutine_handle<>
        {
            h.promise().caller = caller;
            return h;
        }
        auto await_resume() -> T
        {
            if (h.promise().error)
                std::rethrow_exception(h.promise().error);
            if constexpr (!std::is_void_v<T>)
                return std::move(*h.promise().value);
        }
    };
    auto start_in(Root* root) && -> Awaiter
    {
        h_.promise().root = root;
        return {h_};
    }
    [[nodiscard]] auto handle() const -> Handle
    {
        return h_;
    }

private:
    Handle h_;
};
template<class T>
auto Promise<T>::get_return_object() -> Co<T>
{
    return Co<T>{std::coroutine_handle<Promise>::from_promise(*this)};
}
inline auto Promise<void>::get_return_object() -> Co<void>
{
    return Co<void>{std::coroutine_handle<Promise>::from_promise(*this)};
}

/// A top-level coroutine together with what it waits for.
struct RunningTask {
    std::unique_ptr<Root> root = std::make_unique<Root>();
    std::optional<Co<void>> co;

    void set(Co<void> c)
    {
        co.emplace(std::move(c));
        co->handle().promise().root = root.get();
        root->resume_at = co->handle();
    }
    /// True when it has finished.
    auto poll(void* cx, const Ctx* ctx) noexcept -> bool
    {
        root->cx = cx;
        if (root->waiting_for != nullptr)
        {
            if (!root->waiting_for->poll(cx))
                return false;
            root->waiting_for = nullptr;
        }
        root->resume_at.resume();
        if (!co->handle().done())
            return false;
        if (const auto error = co->handle().promise().error)
            report(ctx, error);
        return true;
    }
    static void report(const Ctx* ctx, const std::exception_ptr& error) noexcept
    {
        try
        {
            std::rethrow_exception(error);
        }
        catch (const std::exception& e)
        {
            tmrw_report(ctx, e.what(), std::char_traits<char>::length(e.what()));
        }
        catch (...)
        {
            tmrw_report(ctx, "unknown exception", 17);
        }
    }
};

/// Waits on the graph's clock. False means that the graph is stopping.
struct SleepOp final : PollOp {
    const Ctx* ctx;
    std::int64_t due;
    std::uint64_t key = 0;
    Status status = Status::pending;
    SleepOp(const Ctx* c, std::int64_t d)
        : ctx{c}
        , due{d}
    {
    }
    ~SleepOp()
    {
        if (key != 0)
            tmrw_sleep_cancel(ctx, &key, due);
    }
    auto poll(void* cx) -> bool override
    {
        return (status = tmrw_sleep(ctx, cx, &key, due)) != Status::pending;
    }
    [[nodiscard]] auto result() const -> bool
    {
        return status == Status::ready;
    }
};
struct Sleep {
    const Ctx* ctx;
    Time due;
    [[nodiscard]] auto make_op() const -> SleepOp
    {
        return SleepOp{ctx, due.time_since_epoch().count()};
    }
};

/// Shared by a waiting coroutine and whoever will answer it, which may be another thread.
template<class T>
struct AsyncState {
    std::mutex mutex;
    std::optional<T> value;
    void* waker = nullptr;
    ~AsyncState()
    {
        if (waker != nullptr)
            tmrw_waker_end(waker, false);
    }
    void set_waker(void* next)
    {
        if (waker != nullptr)
            tmrw_waker_end(waker, false);
        waker = next;
    }
};
/// Call this once with the answer, from any thread, even after the coroutine is gone.
template<class T>
class Completer
{
public:
    explicit Completer(std::shared_ptr<AsyncState<T>> s)
        : state_{std::move(s)}
    {
    }
    void operator()(T value) const
    {
        const std::lock_guard lock{state_->mutex};
        state_->value.emplace(std::move(value));
        if (state_->waker != nullptr)
            tmrw_waker_end(std::exchange(state_->waker, nullptr), true);
    }

private:
    std::shared_ptr<AsyncState<T>> state_;
};
template<class T, class Start>
struct AsyncOp final : PollOp {
    const Ctx* ctx;
    Start start;
    std::shared_ptr<AsyncState<T>> state;
    std::optional<T> value;
    AsyncOp(const Ctx* c, Start s)
        : ctx{c}
        , start{std::move(s)}
    {
    }
    ~AsyncOp()
    {
        if (!state)
            return;
        const std::lock_guard lock{state->mutex};
        state->set_waker(nullptr);
    }
    auto poll(void* cx) -> bool override
    {
        if (!state)
        {
            state = std::make_shared<AsyncState<T>>();
            start(Completer<T>{state});
        }
        const std::lock_guard lock{state->mutex};
        if (state->value)
        {
            value = std::move(state->value);
            return true;
        }
        if (const auto s = tmrw_stopping(ctx, cx); s != Status::ready)
            return s == Status::closed;
        state->set_waker(tmrw_waker_new(cx));
        return false;
    }
    auto result() -> std::optional<T>
    {
        return std::move(value);
    }
};
/// Turns a callback API into something to wait for. Empty means that the graph is stopping.
template<class T, class Start>
struct CallAsync {
    const Ctx* ctx;
    Start start;
    auto make_op() -> AsyncOp<T, Start>
    {
        return {ctx, std::move(start)};
    }
};

} // namespace tmrw
