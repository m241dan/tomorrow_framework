#ifndef TOMORROW_FRAMEWORK_HANDLER_CHECKS_HPP
#define TOMORROW_FRAMEWORK_HANDLER_CHECKS_HPP

#include "tomorrow_framework/concepts.hpp"
#include "tomorrow_framework/trace_context.hpp"

#include <any>
#include <concepts>
#include <map>
#include <tuple>
#include <type_traits>
#include <utility>

namespace tmrw::detail {

using HandlerOutputs = std::map<int, std::any>;

template<typename EventHandler, typename Event>
concept has_plain_process = requires(EventHandler handler, Event event) { handler.process(event); };

/**
 * Fails to compile, with a message that says how to fix it, if EventHandler can't process Event.
 *
 * The compiler prints the handler and event types next to the message, as the template arguments of this struct.
 */
template<typename EventHandler, typename Event>
struct handles_event : std::true_type {
    static constexpr bool with_trace = supports_trace_context<EventHandler, Event>;
    static constexpr bool plain = has_plain_process<EventHandler, Event>;

    static_assert(with_trace || plain,
        "EventHandler has no process() overload for Event. Add: auto process(Event) -> std::map<int, std::any>");

    static_assert(with_trace || !plain || supports_event<EventHandler, Event>,
        "EventHandler::process(Event) must return std::map<int, std::any>, which maps each output port to its value");

    static_assert(!with_trace || requires(EventHandler handler, Event event) {
        { handler.process(event, std::declval<TraceContext>()) } -> std::convertible_to<std::tuple<HandlerOutputs, TraceContext>>; }, "EventHandler::process(Event, TraceContext) must return std::tuple<std::map<int, std::any>, tmrw::TraceContext>");
};

template<typename EventHandler, typename InputEvents>
struct handles_events;

template<typename EventHandler, typename... Events>
struct handles_events<EventHandler, std::tuple<Events...>> : std::bool_constant<(handles_event<EventHandler, Events>::value && ...)> {};

} // namespace tmrw::detail

#endif
