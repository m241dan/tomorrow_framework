#ifndef TOMORROW_FRAMEWORK_CONFIG_VALIDATION_HPP
#define TOMORROW_FRAMEWORK_CONFIG_VALIDATION_HPP

#include "tomorrow_framework/config.hpp"

#include <cstddef>
#include <expected>
#include <format>
#include <set>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace tmrw {

/**
 * One problem in a config.
 */
struct ConfigError {
    std::string code;    // Stable identifier for programs to match on, such as "unknown_channel".
    std::string path;    // JSON pointer to the problem, such as "/modules/0/inputs/1".
    std::string message; // Explanation for people. The wording may change.
};

namespace detail {

using ConfigErrors = std::vector<ConfigError>;

/**
 * Checks that a name is present and unique, and adds it to the names seen so far.
 */
inline auto check_name(const std::string& name, const std::string& path, std::set<std::string>& seen, ConfigErrors& errors) -> void
{
    if (name.empty())
    {
        errors.push_back({.code = "empty_name", .path = path + "/name", .message = "The name must not be empty."});
    }
    else if (not seen.insert(name).second)
    {
        errors.push_back({.code = "duplicate_name", .path = path + "/name", .message = std::format("The name \"{}\" is already used.", name)});
    }
}

inline auto check_channel_exists(const std::string& name, std::string path, const std::set<std::string>& channels, ConfigErrors& errors) -> void
{
    if (not channels.contains(name))
    {
        errors.push_back({.code = "unknown_channel", .path = std::move(path), .message = std::format("No channel is named \"{}\".", name)});
    }
}

/**
 * Checks every channel and returns the set of channel names.
 */
inline auto check_channels(const Config& config, ConfigErrors& errors) -> std::set<std::string>
{
    auto names = std::set<std::string>{};
    for (std::size_t index = 0; index < config.channels.size(); ++index)
    {
        const auto& channel = config.channels[index];
        const auto path = std::format("/channels/{}", index);
        check_name(channel.name, path, names, errors);
        if (channel.size < 0)
        {
            errors.push_back({.code = "negative_size", .path = path + "/size", .message = std::format("The size must be 0 or more, but it is {}.", channel.size)});
        }
    }
    return names;
}

inline auto check_modules(const Config& config, const std::set<std::string>& channels, ConfigErrors& errors) -> void
{
    auto names = std::set<std::string>{};
    for (std::size_t index = 0; index < config.modules.size(); ++index)
    {
        const auto& module = config.modules[index];
        const auto path = std::format("/modules/{}", index);
        check_name(module.name, path, names, errors);
        for (std::size_t input = 0; input < module.inputs.size(); ++input)
        {
            check_channel_exists(module.inputs[input], std::format("{}/inputs/{}", path, input), channels, errors);
        }
        for (const auto& [port, channel] : module.outputs)
        {
            check_channel_exists(channel, std::format("{}/outputs/{}", path, port), channels, errors);
        }
    }
}

} // namespace detail

/**
 * Checks what parsing can't: value ranges, unique names, and that modules only use channels that exist.
 *
 * Returns every problem at once.
 */
inline auto validate_config(const Config& config) -> std::expected<void, std::vector<ConfigError>>
{
    auto errors = detail::ConfigErrors{};
    if (config.thread_pool_size < 1)
    {
        errors.push_back({.code = "invalid_thread_pool_size", .path = "/thread_pool_size", .message = std::format("thread_pool_size must be at least 1, but it is {}.", config.thread_pool_size)});
    }
    const auto channels = detail::check_channels(config, errors);
    detail::check_modules(config, channels, errors);

    if (not errors.empty())
    {
        return std::unexpected{std::move(errors)};
    }
    return {};
}

/**
 * Parses and validates a JSON config. A parse failure is returned as a single "parse_error".
 */
inline auto load_config(std::string_view json) -> std::expected<Config, std::vector<ConfigError>>
{
    auto config = make_config(json);
    if (not config)
    {
        return std::unexpected{std::vector<ConfigError>{{.code = "parse_error", .path = "", .message = glz::format_error(config.error(), json)}}};
    }
    if (auto valid = validate_config(*config); not valid)
    {
        return std::unexpected{std::move(valid).error()};
    }
    return *std::move(config);
}

} // namespace tmrw

#endif
