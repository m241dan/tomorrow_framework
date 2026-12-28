#include "tomorrow_framework/config_validation.hpp"

#include <glaze/json/schema.hpp>
#include <glaze/json/write.hpp>

#include <fstream>
#include <iostream>
#include <iterator>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace tmrw_tool {

// Not in the anonymous namespace: Clang rejects glaze reflection on types without external linkage.
struct Report {
    bool valid;
    std::vector<tmrw::ConfigError> errors;
};

} // namespace tmrw_tool

namespace {

using tmrw_tool::Report;

constexpr auto exit_ok = 0;
constexpr auto exit_invalid = 1;
constexpr auto exit_usage = 2;

constexpr std::string_view usage = R"(Usage:
  tmrw validate <graph.json> [--json]   Check a graph config without running it.
  tmrw schema                           Print the JSON schema of the graph config.
  tmrw --help                           Print this message.

Exit codes: 0 valid, 1 invalid config, 2 wrong usage or unreadable file.
)";

auto read_file(const std::string& path) -> std::optional<std::string>
{
    auto file = std::ifstream{path};
    auto text = std::string{std::istreambuf_iterator<char>{file}, {}};
    if (not file.is_open() or file.bad())
    {
        return std::nullopt;
    }
    return text;
}

auto print_json(const auto& value) -> bool
{
    const auto json = glz::write_json(value);
    if (json)
    {
        std::cout << *json << '\n';
    }
    return json.has_value();
}

auto print_errors(const std::string& path, const std::vector<tmrw::ConfigError>& errors) -> void
{
    for (const auto& error : errors)
    {
        std::cerr << path << ": " << error.path << (error.path.empty() ? "" : ": ") << error.message << " [" << error.code << "]\n";
    }
}

auto report_errors(const std::string& path, std::vector<tmrw::ConfigError> errors, bool as_json) -> void
{
    if (not as_json or not print_json(Report{.valid = false, .errors = errors}))
    {
        print_errors(path, errors);
    }
}

auto validate(const std::string& path, bool as_json) -> int
{
    const auto text = read_file(path);
    if (not text)
    {
        report_errors(path, {{.code = "unreadable_file", .path = "", .message = "Can't read the file."}}, as_json);
        return exit_usage;
    }
    if (const auto config = tmrw::load_config(*text); not config)
    {
        report_errors(path, config.error(), as_json);
        return exit_invalid;
    }
    if (not as_json or not print_json(Report{.valid = true, .errors = {}}))
    {
        std::cout << path << " is valid.\n";
    }
    return exit_ok;
}

auto print_schema() -> int
{
    const auto schema = glz::write_json_schema<tmrw::Config>();
    if (not schema)
    {
        std::cerr << "Can't generate the schema.\n";
        return exit_invalid;
    }
    std::cout << *schema << '\n';
    return exit_ok;
}

auto run_validate(std::span<const std::string> args) -> std::optional<int>
{
    const auto as_json = args.size() == 2 and args[1] == "--json";
    if (args.size() == 1 or as_json)
    {
        return validate(args[0], as_json);
    }
    return std::nullopt;
}

auto run(std::span<const std::string> args) -> std::optional<int>
{
    if (args.empty())
    {
        return std::nullopt;
    }
    if (args[0] == "validate")
    {
        return run_validate(args.subspan(1));
    }
    if (args.size() == 1 and args[0] == "schema")
    {
        return print_schema();
    }
    if (args.size() == 1 and args[0] == "--help")
    {
        std::cout << usage;
        return exit_ok;
    }
    return std::nullopt;
}

} // namespace

auto main(int argc, char* argv[]) -> int
{
    const auto args = std::vector<std::string>(argv + 1, argv + argc);
    if (const auto exit_code = run(args))
    {
        return *exit_code;
    }
    std::cerr << usage;
    return exit_usage;
}
