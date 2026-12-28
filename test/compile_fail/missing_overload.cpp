#include "tomorrow_framework.hpp"

struct Number : tmrw::Event<int> {};
struct Text : tmrw::Event<std::string> {};

struct Handler {
    static auto process(Number) -> std::map<int, std::any>;
};

template struct tmrw::AsioProcessor<Handler, tmrw::InputEvents<Number, Text>>;
