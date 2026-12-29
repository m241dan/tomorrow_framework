// How C++ describes its message types to the Rust core. Mirrors src/types.rs.
#pragma once
#include <cstddef>
#include <cstdint>
#include <memory>
#include <new>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>

namespace tmrw {

struct TypeOps {
    std::uint64_t schema_id;
    std::uint64_t repr_id;
    const char* name;
    std::size_t name_len;
    std::size_t size;
    std::size_t align;
    void (*relocate)(std::byte*, std::byte*) noexcept;
    void (*drop)(std::byte*) noexcept;
    void (*raw)(const std::byte*, std::byte*) noexcept;
    bool (*own)(const std::byte*, std::byte*) noexcept;
};

struct RawSlice {
    const void* ptr;
    std::size_t len;
    [[nodiscard]] auto text() const -> std::string_view
    {
        return {static_cast<const char*>(ptr), len};
    }
    template<class T>
    [[nodiscard]] auto as() const -> const T*
    {
        return static_cast<const T*>(ptr);
    }
};

consteval auto fnv(std::string_view text, std::uint64_t h = 0xcbf29ce484222325ULL) -> std::uint64_t
{
    for (const char c : text)
        h = (h ^ static_cast<unsigned char>(c)) * 0x100000001b3ULL;
    return h;
}

template<class T>
void relocate_erased(std::byte* from, std::byte* to) noexcept
{
    auto* value = std::launder(reinterpret_cast<T*>(from));
    ::new (static_cast<void*>(to)) T(std::move(*value));
    std::destroy_at(value);
}
template<class T>
void drop_erased(std::byte* p) noexcept
{
    std::destroy_at(std::launder(reinterpret_cast<T*>(p)));
}

template<class T>
struct Convert; // for messages with strings or lists
template<class T>
void raw_erased(const std::byte* p, std::byte* out) noexcept
{
    ::new (static_cast<void*>(out)) typename Convert<T>::Raw(Convert<T>::raw(*std::launder(reinterpret_cast<const T*>(p))));
}
template<class T>
auto own_erased(const std::byte* raw, std::byte* out) noexcept -> bool
{
    ::new (static_cast<void*>(out)) T(Convert<T>::own(*reinterpret_cast<const typename Convert<T>::Raw*>(raw)));
    return true;
}

template<class T>
consteval auto flat_ops(std::uint64_t id, std::string_view name) -> TypeOps
{
    static_assert(std::is_trivially_copyable_v<T>);
    return {id, id, name.data(), name.size(), sizeof(T), alignof(T), nullptr, nullptr, nullptr, nullptr};
}
template<class T>
consteval auto owning_ops(std::uint64_t id, std::uint64_t repr, std::string_view name) -> TypeOps
{
    return {id, repr, name.data(), name.size(), sizeof(T), alignof(T),
        &relocate_erased<T>, &drop_erased<T>, &raw_erased<T>, &own_erased<T>};
}

// A type that isn't in messages.json can still travel between C++ modules, whatever is in it.
template<class T>
consteval auto local_name() -> std::string_view
{
    return __PRETTY_FUNCTION__;
}
template<class T>
struct Wire {
    static constexpr std::uint64_t id = fnv(local_name<T>());
    static constexpr TypeOps ops{id, id, local_name<T>().data(), local_name<T>().size(), sizeof(T), alignof(T),
        &relocate_erased<T>, &drop_erased<T>, nullptr, nullptr};
};
template<>
struct Wire<double> {
    static constexpr TypeOps ops = flat_ops<double>(fnv("f64"), "f64");
};
template<>
struct Wire<std::uint64_t> {
    static constexpr TypeOps ops = flat_ops<std::uint64_t>(fnv("u64"), "u64");
};
template<>
struct Wire<std::int64_t> {
    static constexpr TypeOps ops = flat_ops<std::int64_t>(fnv("i64"), "i64");
};
template<>
struct Wire<std::int32_t> {
    static constexpr TypeOps ops = flat_ops<std::int32_t>(fnv("i32"), "i32");
};
template<>
struct Wire<std::uint32_t> {
    static constexpr TypeOps ops = flat_ops<std::uint32_t>(fnv("u32"), "u32");
};
template<>
struct Convert<std::string> {
    using Raw = RawSlice;
    static auto raw(const std::string& v) -> Raw
    {
        return {v.data(), v.size()};
    }
    static auto own(const Raw& raw) -> std::string
    {
        return std::string{raw.text()};
    }
};
template<>
struct Wire<std::string> {
    static constexpr TypeOps ops = owning_ops<std::string>(fnv("string"), fnv("cpp:string"), "string");
};

// Says which message a view reads in place. The primary template is for types that aren't views.
template<class T>
struct ViewOf {
    using Owner = void;
};
template<>
struct ViewOf<std::string_view> {
    using Owner = std::string;
    static auto borrow(const RawSlice& raw) -> std::string_view
    {
        return raw.text();
    }
};
template<class T>
concept view_type = !std::is_void_v<typename ViewOf<T>::Owner>;

} // namespace tmrw
