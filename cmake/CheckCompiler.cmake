# Stops at configure time, before any dependency is downloaded, when the compiler or its standard library lacks
# the C++23 features the framework uses. Without this check the build fails with pages of errors about `this`.
include(CheckCXXSourceCompiles)

# Test builds don't inherit this setting by default.
list(APPEND CMAKE_TRY_COMPILE_PLATFORM_VARIABLES CMAKE_CXX_SCAN_FOR_MODULES)

check_cxx_source_compiles("
#include <expected>
struct Base { auto self(this auto&& self) -> decltype(auto) { return self; } };
auto main() -> int { std::expected<int, int> value{0}; Base{}.self(); return *value; }
" TMRW_COMPILER_IS_SUPPORTED)

if(NOT TMRW_COMPILER_IS_SUPPORTED)
    message(FATAL_ERROR
        "tomorrow_framework needs a compiler with C++23 deducing `this` and `std::expected`: "
        "GCC 14 or newer, or Clang 19 or newer with libstdc++ 14 or newer.\n"
        "Found ${CMAKE_CXX_COMPILER_ID} ${CMAKE_CXX_COMPILER_VERSION} at ${CMAKE_CXX_COMPILER}.\n"
        "Choose another compiler in a fresh build directory, for example with "
        "`cmake --workflow --preset gcc-14`, or pass -DCMAKE_CXX_COMPILER=g++-14."
    )
endif()
