// The smallest complete module: it reads an int, doubles it and writes it to output port 1.

#include "tomorrow_framework.hpp"

#include <boost/asio/any_io_executor.hpp>
#include <boost/asio/io_context.hpp>

#include <any>
#include <iostream>
#include <map>
#include <memory>
#include <utility>

namespace {

constexpr auto output_port = 1;
constexpr auto channel_size = 10;

// 1. An event names one input and the type of its data.
struct Number : tmrw::Event<int> {};

// 2. The handler holds the logic. It returns a value for each output port that should send one.
struct DoublerHandler {
    static auto process(Number number) -> std::map<int, std::any>
    {
        return {{output_port, number.data * 2}};
    }
};

// 3. The module joins the handler to its inputs. Input channel N delivers the Nth event in InputEvents.
struct Doubler : DoublerHandler, tmrw::AsioProcessor<DoublerHandler, tmrw::InputEvents<Number>> {
    using AsioProcessor_t = tmrw::AsioProcessor<DoublerHandler, tmrw::InputEvents<Number>>;

    Doubler(boost::asio::any_io_executor executor, tmrw::Channels channels)
        : AsioProcessor_t{.executor = std::move(executor), .channels = std::move(channels)}
    {
    }
};

} // namespace

auto main() -> int
{
    auto context = boost::asio::io_context{};
    const auto numbers = std::make_shared<tmrw::Channel>(context, channel_size);
    const auto doubled = std::make_shared<tmrw::Channel>(context, channel_size);

    auto doubler = Doubler{context.get_executor(), {.inputs = {numbers}, .outputs = {{output_port, {doubled}}}}};
    doubler.spawn_processors();

    for (const auto number : {1, 2, 3})
    {
        numbers->try_send(boost::system::error_code{}, tmrw::make_gmd(number));
    }
    context.poll(); // run until every module is waiting for input

    while (doubled->try_receive([](boost::system::error_code, const tmrw::GenericModuleData& message) {
        // This is a pointer. It is null when the message holds another type.
        if (const auto* value = std::get<int>(message))
        {
            std::cout << *value << '\n';
        }
    }))
    {
    }
    return 0;
}
