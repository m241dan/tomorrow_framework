// Turns a plain handler, or a source with a coroutine, into a module that the Rust core can run.
#pragma once
#include "tmrw/async.hpp"
#include "tmrw/types.hpp"
#include <array>
#include <expected>
#include <glaze/glaze.hpp>
#include <map>
#include <tuple>
#include <vector>

namespace tmrw {

// ---- Ports ----------------------------------------------------------------------------------------------------------
template<class T>
struct Carried {
    using type = T;
};
template<class T>
struct Carried<std::optional<T>> {
    using type = T;
};

template<int Index, auto Field>
struct Port;
template<int Index, class S, class F, F S::*Field>
struct Port<Index, Field> {
    static constexpr int index = Index;
    static constexpr auto field = Field;
    using Struct = S;
    using Type = typename Carried<F>::type;
};
template<class... P>
struct OutputPorts {
    static constexpr std::size_t count = sizeof...(P);
    template<class S>
    static constexpr bool has = (std::is_same_v<typename P::Struct, S> || ...);
};
template<class... E>
struct InputEvents {};

template<class E>
using DataOf = std::remove_cvref_t<decltype(E::data)>;

// ---- ABI ------------------------------------------------------------------------------------------------------------
struct CPort {
    std::uint32_t index;
    bool borrow;
    const TypeOps* ops;
};
struct CModuleType {
    const char* name;
    std::size_t name_len;
    const CPort* inputs;
    std::size_t input_count;
    const CPort* outputs;
    std::size_t output_count;
    void* (*make)(const char*, std::size_t, void* error) noexcept;
    void (*start)(void*, const Ctx*) noexcept;
    bool (*poll)(void*, std::size_t, void* cx) noexcept;
    void (*drop_task)(void*, std::size_t) noexcept;
    void (*destroy)(void*) noexcept;
};
inline auto registered() -> std::vector<const CModuleType*>&
{
    static std::vector<const CModuleType*> list;
    return list;
}

template<class T>
consteval auto input_port() -> CPort
{
    if constexpr (view_type<T>)
        return {0, true, &Wire<typename ViewOf<T>::Owner>::ops};
    else
        return {0, false, &Wire<T>::ops};
}

// ---- Sending --------------------------------------------------------------------------------------------------------
template<class T>
union Slot
{
    T value;
    Slot()
    {
    }
    ~Slot()
    {
    }
};

/// Sends an output struct: each field to every channel of its port, one after another.
template<class S, class... P>
struct SendOp;
template<class S, class... P>
struct SendOp<S, OutputPorts<P...>> final : PollOp {
    const Ctx* ctx;
    S out;
    Meta meta;
    std::size_t port = 0;
    std::size_t chan = 0;
    std::uint64_t key = 0;
    bool live = false;
    bool ok = true;
    std::tuple<Slot<typename P::Type>...> slots;

    SendOp(const Ctx* c, S o, const Meta& m)
        : ctx{c}
        , out{std::move(o)}
        , meta{m}
    {
    }
    ~SendOp()
    {
        if (key != 0)
            tmrw_send_cancel(ctx, port, chan, &key);
        if (live)
            at_port([this]<std::size_t I, class Q>() { std::destroy_at(&std::get<I>(slots).value); });
    }
    auto poll(void* cx) -> bool override
    {
        while (port < sizeof...(P))
        {
            bool waiting = false;
            at_port([&]<std::size_t I, class Q>() { waiting = !send_port<I, Q>(cx); });
            if (waiting)
                return false;
            if (!ok)
                return true;
            ++port;
            chan = 0;
        }
        return true;
    }
    [[nodiscard]] auto result() const -> bool
    {
        return ok;
    }

private:
    template<class F>
    void at_port(F f)
    {
        [&]<std::size_t... I>(std::index_sequence<I...>) {
            ((I == port ? (f.template operator()<I, P>(), 0) : 0), ...);
        }(std::index_sequence_for<P...>{});
    }
    template<std::size_t I, class Q>
    auto send_port(void* cx) -> bool
    {
        if constexpr (std::is_same_v<typename Q::Struct, S>)
        {
            using T = typename Q::Type;
            auto& slot = std::get<I>(slots).value;
            const auto n = tmrw_fan_out(ctx, I);
            while (chan < n)
            {
                if (!live)
                {
                    T* from = nullptr;
                    auto& field = out.*Q::field;
                    if constexpr (std::is_same_v<std::remove_reference_t<decltype(field)>, T>)
                        from = &field;
                    else if (field)
                        from = &*field;
                    if (from == nullptr)
                        return true; // an empty optional sends nothing
                    if (chan + 1 == n)
                        std::construct_at(&slot, std::move(*from));
                    else if constexpr (std::is_copy_constructible_v<T>)
                        std::construct_at(&slot, *from);
                    else
                        std::terminate(); // the prototype doesn't check this earlier
                    live = true;
                }
                const auto status = tmrw_send(ctx, I, chan, cx, &key, &meta, &slot);
                if (status == Status::pending)
                    return false;
                if (status == Status::closed)
                {
                    ok = false;
                    return true;
                }
                live = false; // the channel owns it now
                key = 0;
                ++chan;
            }
        }
        return true;
    }
};
template<class S, class Ports>
struct Send {
    const Ctx* ctx;
    S out;
    Meta meta;
    auto make_op() -> SendOp<S, Ports>
    {
        return {ctx, std::move(out), meta};
    }
};

// ---- Receiving ------------------------------------------------------------------------------------------------------
template<class T>
struct Storage {
    using type = T;
};
template<view_type T>
struct Storage<T> {
    using type = typename Convert<typename ViewOf<T>::Owner>::Raw;
};

template<class T>
struct RecvOp final : PollOp {
    const Ctx* ctx;
    std::size_t input;
    void* dst;
    Meta* meta;
    Status status = Status::pending;
    RecvOp(const Ctx* c, std::size_t i, void* d, Meta* m)
        : ctx{c}
        , input{i}
        , dst{d}
        , meta{m}
    {
    }
    ~RecvOp()
    {
        if (status == Status::pending)
            tmrw_recv_cancel(ctx, input);
    }
    auto poll(void* cx) -> bool override
    {
        return (status = tmrw_recv(ctx, input, cx, dst, meta)) != Status::pending;
    }
    [[nodiscard]] auto result() const -> Status
    {
        return status;
    }
};
template<class T>
struct Recv {
    const Ctx* ctx;
    std::size_t input;
    void* dst;
    Meta* meta;
    [[nodiscard]] auto make_op() const -> RecvOp<T>
    {
        return {ctx, input, dst, meta};
    }
};

// ---- Handlers -------------------------------------------------------------------------------------------------------
template<class T>
struct Outcome {
    using Struct = T;
};
template<class T>
struct Outcome<std::expected<T, std::string>> {
    using Struct = T;
};

template<class H>
struct ConfigOf {
    using type = std::tuple<>;
};
template<class H>
    requires requires { typename H::Config_t; }
struct ConfigOf<H> {
    using type = typename H::Config_t;
};

/// Reads the settings, checks them and builds the object. Fills `error` when something is wrong.
template<class H>
auto make_object(std::string_view json, std::string& error) -> std::unique_ptr<H>
{
    if constexpr (!requires { typename H::Config_t; })
        return std::make_unique<H>();
    else
    {
        typename H::Config_t config{};
        if (const auto e = glz::read_json(config, json))
        {
            error = glz::format_error(e, json);
            return nullptr;
        }
        if constexpr (requires { H::validate(config); })
            for (const auto& [path, what] : H::validate(config))
                error += path + ": " + what + "; ";
        return error.empty() ? std::make_unique<H>(config) : nullptr;
    }
}

template<class Object, class Inputs, class Ports>
class HandlerModule;
template<class H, class... E, class... P>
class HandlerModule<H, InputEvents<E...>, OutputPorts<P...>>
{
public:
    using Object = H;
    using Ports = OutputPorts<P...>;
    static constexpr std::size_t tasks = sizeof...(E);
    static constexpr std::array<CPort, sizeof...(E)> inputs{input_port<DataOf<E>>()...};
    static constexpr std::array<CPort, sizeof...(P)> outputs{CPort{P::index, false, &Wire<typename P::Type>::ops}...};

    explicit HandlerModule(std::unique_ptr<H> h)
        : handler_{std::move(h)}
    {
    }
    void start(const Ctx* ctx, std::array<RunningTask, tasks>& running)
    {
        [&]<std::size_t... I>(std::index_sequence<I...>) { (running[I].set(loop<I, E>(ctx)), ...); }(std::index_sequence_for<E...>{});
    }

private:
    template<class Ev>
    auto call(Ev&& event, Time time, std::chrono::nanoseconds elapsed)
    {
        if constexpr (requires { handler_->process(std::forward<Ev>(event)); })
            return handler_->process(std::forward<Ev>(event));
        else if constexpr (requires { handler_->process(std::forward<Ev>(event), time); })
            return handler_->process(std::forward<Ev>(event), time);
        else
            return handler_->process(std::forward<Ev>(event), elapsed);
    }
    template<class Result, class Ev>
    auto try_call(Ev&& event, Time time, std::chrono::nanoseconds elapsed) -> std::expected<Result, std::string>
    {
        try
        {
            return call(std::forward<Ev>(event), time, elapsed);
        }
        catch (const std::exception& e)
        {
            return std::unexpected{std::string{"exception: "} + e.what()};
        }
        catch (...)
        {
            return std::unexpected{"unknown exception"};
        }
    }
    /// Calls the handler with the received value, and ends the value.
    template<class Struct, class Ev, class S>
    auto handle(Status status, S& slot, Time time, std::chrono::nanoseconds elapsed)
        -> std::expected<Struct, std::string>
    {
        using Data = DataOf<Ev>;
        if (status != Status::ready)
            return std::unexpected{"unreadable message"};
        if constexpr (view_type<Data>)
            return try_call<Struct>(Ev{ViewOf<Data>::borrow(slot.value)}, time, elapsed);
        else
        {
            struct End {
                S& slot;
                ~End()
                {
                    std::destroy_at(&slot.value);
                }
            } const end{slot};
            return try_call<Struct>(Ev{std::move(slot.value)}, time, elapsed);
        }
    }
    template<std::size_t I, class Ev>
    auto loop(const Ctx* ctx) -> Co<void>
    {
        using Data = DataOf<Ev>;
        using Returned = decltype(call(std::declval<Ev>(), Time{}, std::chrono::nanoseconds{}));
        using Struct = typename Outcome<Returned>::Struct;
        static_assert(std::is_void_v<Struct> || Ports::template has<Struct>, "process must return a struct named in OutputPorts");
        Slot<typename Storage<Data>::type> slot;
        Meta meta;
        std::int64_t last = tmrw_now(ctx);
        for (;;)
        {
            const auto status = co_await Recv<Data>{ctx, I, &slot, &meta};
            if (status == Status::closed)
                co_return;
            const auto elapsed = std::chrono::nanoseconds{std::max<std::int64_t>(0, meta.time_ns - last)};
            last = std::max(last, meta.time_ns);
            if constexpr (std::is_void_v<Struct>)
            {
                static_assert(!std::is_void_v<Returned>, "the prototype wants an output struct or std::expected<void, std::string>");
            }
            else
            {
                auto out = handle<Struct, Ev>(status, slot, Time{std::chrono::nanoseconds{meta.time_ns}}, elapsed);
                if (out)
                    static_cast<void>(co_await Send<Struct, Ports>{ctx, std::move(*out), meta});
                else
                    tmrw_report(ctx, out.error().data(), out.error().size());
            }
            tmrw_done(ctx);
        }
    }
    std::unique_ptr<H> handler_;
};

// ---- Sources --------------------------------------------------------------------------------------------------------
template<class Ports>
class Source
{
public:
    explicit Source(const Ctx* ctx)
        : ctx_{ctx}
    {
    }
    /// co_await it. Waits while a channel is full. False means that the graph is stopping.
    template<class S>
    auto emit(S out) const -> Send<S, Ports>
    {
        return {ctx_, std::move(out), Meta{.time_ns = tmrw_now(ctx_)}};
    }
    [[nodiscard]] auto sleep_until(Time due) const -> Sleep
    {
        return {ctx_, due};
    }
    [[nodiscard]] auto now() const -> Time
    {
        return Time{std::chrono::nanoseconds{tmrw_now(ctx_)}};
    }
    template<class T, class Start>
    auto call_async(Start start) const -> CallAsync<T, Start>
    {
        return {ctx_, std::move(start)};
    }

private:
    const Ctx* ctx_;
};
template<class S, class Ports>
class SourceModule;
template<class S, class... P>
class SourceModule<S, OutputPorts<P...>>
{
public:
    using Object = S;
    static constexpr std::size_t tasks = 1;
    static constexpr std::array<CPort, 0> inputs{};
    static constexpr std::array<CPort, sizeof...(P)> outputs{CPort{P::index, false, &Wire<typename P::Type>::ops}...};
    explicit SourceModule(std::unique_ptr<S> s)
        : source_{std::move(s)}
    {
    }
    void start(const Ctx* ctx, std::array<RunningTask, 1>& running)
    {
        running[0].set(source_->run(Source<OutputPorts<P...>>{ctx}));
    }

private:
    std::unique_ptr<S> source_;
};

// ---- Registration ---------------------------------------------------------------------------------------------------
template<class M>
struct Holder {
    M module;
    const Ctx* ctx = nullptr;
    std::array<RunningTask, M::tasks> running;
};
template<class M>
struct Register {
    CModuleType type;
    explicit Register(std::string_view name)
        : type{name.data(), name.size(), M::inputs.data(), M::inputs.size(), M::outputs.data(), M::outputs.size(),
              [](const char* json, std::size_t len, void* error) noexcept -> void* {
                  std::string text;
                  auto object = make_object<typename M::Object>({json, len}, text);
                  if (object)
                      return new Holder<M>{M{std::move(object)}, nullptr, {}};
                  tmrw_error_text(error, text.data(), text.size());
                  return nullptr;
              },
              [](void* p, const Ctx* ctx) noexcept {
                  auto* h = static_cast<Holder<M>*>(p);
                  h->ctx = ctx;
                  h->module.start(ctx, h->running);
              },
              [](void* p, std::size_t i, void* cx) noexcept -> bool {
                  auto* h = static_cast<Holder<M>*>(p);
                  return h->running[i].poll(cx, h->ctx);
              },
              [](void* p, std::size_t i) noexcept { static_cast<Holder<M>*>(p)->running[i].co.reset(); },
              [](void* p) noexcept { delete static_cast<Holder<M>*>(p); }}
    {
        registered().push_back(&type);
    }
};

} // namespace tmrw

#define TMRW_CAT2(a, b) a##b
#define TMRW_CAT(a, b) TMRW_CAT2(a, b)
#define TMRW_REGISTER_MODULE(Type, name)                                 \
    static const tmrw::Register<Type> TMRW_CAT(tmrw_register_, __LINE__) \
    {                                                                    \
        name                                                             \
    }
