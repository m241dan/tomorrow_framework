#include "tomorrow_framework.hpp"

struct Number : tmrw::Event<int> {};

struct Handler {
    static auto process(Number) -> std::map<int, int>;
};

template struct tmrw::AsioProcessor<Handler, tmrw::InputEvents<Number>>;
