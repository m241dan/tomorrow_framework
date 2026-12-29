#include "tmrw/module.hpp"

extern "C" auto tmrw_cpp_modules(std::size_t* count) noexcept -> const tmrw::CModuleType* const*
{
    *count = tmrw::registered().size();
    return tmrw::registered().data();
}
