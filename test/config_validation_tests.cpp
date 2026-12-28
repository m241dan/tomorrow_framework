// Test Includes
#include <catch2/catch_test_macros.hpp>

#include "tomorrow_framework/config_validation.hpp"

#include <string>
#include <utility>
#include <vector>

namespace {

auto valid_config() -> tmrw::Config
{
    return {
        .thread_pool_size = 1,
        .channels = {{.name = "in", .size = 0}, {.name = "out", .size = 10}},
        .modules = {{.name = "one", .config = "", .inputs = {"in"}, .outputs = {{1, "out"}}}},
    };
}

using CodeAndPath = std::pair<std::string, std::string>;

auto problems(const tmrw::Config& config) -> std::vector<CodeAndPath>
{
    auto found = std::vector<CodeAndPath>{};
    if (const auto result = tmrw::validate_config(config); not result)
    {
        for (const auto& error : result.error())
        {
            found.emplace_back(error.code, error.path);
        }
    }
    return found;
}

} // namespace

TEST_CASE("A valid config has no problems")
{
    REQUIRE(tmrw::validate_config(valid_config()));
}

TEST_CASE("Each config rule reports its code and path")
{
    auto config = valid_config();

    SECTION("thread_pool_size below 1")
    {
        config.thread_pool_size = 0;
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"invalid_thread_pool_size", "/thread_pool_size"}});
    }
    SECTION("negative channel size")
    {
        config.channels[1].size = -1;
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"negative_size", "/channels/1/size"}});
    }
    SECTION("empty channel name")
    {
        config.channels.push_back({.name = "", .size = 1});
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"empty_name", "/channels/2/name"}});
    }
    SECTION("duplicate channel name")
    {
        config.channels.push_back({.name = "in", .size = 1});
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"duplicate_name", "/channels/2/name"}});
    }
    SECTION("empty module name")
    {
        config.modules[0].name = "";
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"empty_name", "/modules/0/name"}});
    }
    SECTION("duplicate module name")
    {
        config.modules.push_back(config.modules[0]);
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"duplicate_name", "/modules/1/name"}});
    }
    SECTION("unknown input channel")
    {
        config.modules[0].inputs.emplace_back("nope");
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"unknown_channel", "/modules/0/inputs/1"}});
    }
    SECTION("unknown output channel")
    {
        config.modules[0].outputs[2] = "nope";
        REQUIRE(problems(config) == std::vector<CodeAndPath>{{"unknown_channel", "/modules/0/outputs/2"}});
    }
}

TEST_CASE("Every problem is reported at once")
{
    auto config = valid_config();
    config.thread_pool_size = -2;
    config.channels[0].size = -1;
    config.modules[0].inputs[0] = "nope";
    REQUIRE(problems(config).size() == 3);
}

TEST_CASE("load_config parses and validates")
{
    SECTION("valid")
    {
        const auto config = tmrw::load_config(R"({"thread_pool_size": 1, "channels": [{"name": "a", "size": 1}]})");
        REQUIRE(config);
        REQUIRE(config->channels.at(0).name == "a");
    }
    SECTION("not JSON")
    {
        const auto config = tmrw::load_config("nope");
        REQUIRE(not config);
        REQUIRE(config.error().at(0).code == "parse_error");
    }
    SECTION("invalid value")
    {
        const auto config = tmrw::load_config(R"({"thread_pool_size": 0})");
        REQUIRE(not config);
        REQUIRE(config.error().at(0).code == "invalid_thread_pool_size");
    }
}
