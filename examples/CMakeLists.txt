add_executable(doubler doubler/main.cpp)
target_link_libraries(doubler PRIVATE tomorrow_framework::tomorrow_framework)
set_target_properties(doubler PROPERTIES RUNTIME_OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/bin)

if(BUILD_TESTING)
    add_test(NAME Example.Doubler COMMAND doubler)
    set_tests_properties(Example.Doubler PROPERTIES PASS_REGULAR_EXPRESSION "^2\n4\n6\n$")
endif()
