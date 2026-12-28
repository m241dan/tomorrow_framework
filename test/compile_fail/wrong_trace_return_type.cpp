#include "tomorrow_framework.hpp"

struct Number : tmrw::Event<int> {};

struct Handler {
    static auto process(Number, tmrw::TraceContext) -> std::map<int, std::any>;
};

template struct tmrw::AsioProcessor<Handler, tmrw::InputEvents<Number>>;
