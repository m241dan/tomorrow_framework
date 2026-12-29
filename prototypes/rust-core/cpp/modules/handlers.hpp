// Plain handlers. Standard headers and generated messages only, nothing from the framework.
#pragma once
#include "messages.hpp"
#include <chrono>
#include <cstdint>
#include <expected>
#include <map>
#include <optional>
#include <stdexcept>
#include <string>

// The two handlers below are the ones from the Config and Time design docs, unchanged except for the namespaces.
namespace gain {
struct GainConfig {
    double gain = 1.0;
};
struct Sample {
    double data;
};
struct Scaled {
    double value;
};
class GainHandler
{
public:
    using Config_t = GainConfig;
    explicit GainHandler(GainConfig config)
        : gain_{config.gain}
    {
    }
    static auto validate(const GainConfig& config) -> std::map<std::string, std::string>
    {
        if (config.gain <= 0)
            return {{"/gain", "gain must be above 0"}};
        return {};
    }
    auto process(Sample sample) const -> Scaled
    {
        return {.value = sample.data * gain_};
    }

private:
    double gain_;
};
} // namespace gain

namespace fall {
struct Tick {
    std::uint64_t data;
};
struct Out {
    double height;
};
class Fall
{
public:
    auto process(Tick, std::chrono::nanoseconds elapsed) -> Out
    {
        const auto seconds = std::chrono::duration<double>(elapsed).count();
        speed_ += 9.81 * seconds;
        height_ -= speed_ * seconds;
        return {.height = height_};
    }

private:
    double speed_ = 0.0;
    double height_ = 100.0;
};
} // namespace fall

struct SampleIn {
    Sample data;
};
struct SampleOut {
    Sample sample;
};
struct Relay {
    static auto process(SampleIn in) -> SampleOut
    {
        return {{in.data.seq, in.data.value + 1.0}};
    }
};
/// Fails on every third message: once with an error, then with an exception.
struct Flaky {
    static auto process(SampleIn in) -> std::expected<SampleOut, std::string>
    {
        if (in.data.seq % 6 == 2)
            return std::unexpected{"seq " + std::to_string(in.data.seq)};
        if (in.data.seq % 6 == 5)
            throw std::runtime_error{"seq " + std::to_string(in.data.seq)};
        return SampleOut{in.data};
    }
};

struct UntilConfig {
    std::uint64_t until = 0;
};
struct StopOut {
    std::optional<std::string> finished;
};
/// Stops the graph once it has seen `until` messages. The sum goes into the reason, so that a run can be checked.
class Sink
{
public:
    using Config_t = UntilConfig;
    explicit Sink(UntilConfig c)
        : until_{c.until}
    {
    }
    auto process(SampleIn in) -> StopOut
    {
        return count(in.data.value);
    }

protected:
    auto count(double value) -> StopOut
    {
        sum_ += value;
        if (++seen_ != until_)
            return {};
        return {"sum " + std::to_string(sum_)};
    }

private:
    std::uint64_t until_;
    std::uint64_t seen_ = 0;
    double sum_ = 0;
};

struct ReadingIn {
    const Reading& data;
};
struct ReadingViewIn {
    ReadingView data;
};
struct ReadingOut {
    Reading reading;
};
class ReadingSink : public Sink
{
public:
    using Sink::Sink;
    auto process(ReadingIn in) -> StopOut
    {
        return count(double(in.data.sensor.size()) + in.data.values.back());
    }
};
class ReadingViewSink : public Sink
{
public:
    using Sink::Sink;
    auto process(ReadingViewIn in) -> StopOut
    {
        return count(double(in.data.sensor.size()) + in.data.values.back());
    }
};

/// A type that only C++ knows. It points into itself, so copying its bytes would break it.
struct SelfPointing {
    std::string text;
    const std::string* me = &text;
    SelfPointing() = default;
    explicit SelfPointing(std::string t)
        : text{std::move(t)}
    {
    }
    SelfPointing(SelfPointing&& o) noexcept
        : text{std::move(o.text)}
    {
    }
    auto operator=(SelfPointing&&) -> SelfPointing& = delete;
};
struct LocalIn {
    SelfPointing data;
};
struct LocalOut {
    SelfPointing local;
};
struct ToLocal {
    static auto process(SampleIn in) -> LocalOut
    {
        return {SelfPointing{"a text that is too long for the string itself " + std::to_string(in.data.seq)}};
    }
};
struct FromLocal {
    static auto process(LocalIn in) -> std::expected<SampleOut, std::string>
    {
        if (in.data.me != &in.data.text)
            return std::unexpected{"the bytes were copied"};
        return SampleOut{{0, double(in.data.me->size())}};
    }
};
