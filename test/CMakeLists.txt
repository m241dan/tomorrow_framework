find_package(Catch2 REQUIRED)

add_library(test_support test_support.cpp)
add_library(test_support::test_support ALIAS test_support)
target_link_libraries(test_support
    PUBLIC
        tomorrow_framework::tomorrow_framework
)
target_include_directories(test_support
    PUBLIC
        $<INSTALL_INTERFACE:include/test_support>
        $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include/test_support>
)

add_executable(module_tests module_tests.cpp)
target_link_libraries(module_tests
    PRIVATE
        Catch2::Catch2WithMain
        tomorrow_framework::tomorrow_framework
        test_support::test_support
)
target_compile_features(module_tests INTERFACE cxx_std_23)
add_test(NAME ModuleTests COMMAND module_tests)

add_executable(type_traits_tests type_traits_tests.cpp)
target_link_libraries(type_traits_tests PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(type_traits_tests INTERFACE cxx_std_23)
add_test(NAME TypeTraitsTests COMMAND type_traits_tests)

add_executable(concepts_tests concepts_tests.cpp)
target_link_libraries(concepts_tests PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(concepts_tests INTERFACE cxx_std_23)
add_test(NAME ConceptsTests COMMAND concepts_tests)

add_executable(generic_module_data generic_module_data_tests.cpp)
target_link_libraries(generic_module_data PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(generic_module_data INTERFACE cxx_std_23)
add_test(NAME GenericModuleDataTests COMMAND generic_module_data)

add_executable(strand_tests strand_tests.cpp)
target_link_libraries(strand_tests PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(strand_tests INTERFACE cxx_std_23)
add_test(NAME StrandTests COMMAND strand_tests)

add_executable(config_tests config_tests.cpp)
target_link_libraries(config_tests PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(config_tests INTERFACE cxx_std_23)
add_test(NAME ConfigTests COMMAND config_tests)

add_executable(factory_tests factory_tests.cpp)
target_link_libraries(factory_tests PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(factory_tests INTERFACE cxx_std_23)
add_test(NAME FactoryTests COMMAND factory_tests)

add_executable(config_validation_tests config_validation_tests.cpp)
target_link_libraries(config_validation_tests PRIVATE Catch2::Catch2WithMain tomorrow_framework::tomorrow_framework)
target_compile_features(config_validation_tests INTERFACE cxx_std_23)
add_test(NAME ConfigValidationTests COMMAND config_validation_tests)

# Each file in compile_fail must fail to compile, with an error that contains the expected text.
function(add_compile_fail_test name expected_error)
    add_library(${name} OBJECT EXCLUDE_FROM_ALL compile_fail/${name}.cpp)
    target_link_libraries(${name} PRIVATE tomorrow_framework::tomorrow_framework)
    add_test(NAME CompileFail.${name} COMMAND ${CMAKE_COMMAND} --build ${CMAKE_BINARY_DIR} --target ${name} --config $<CONFIG>)
    set_tests_properties(CompileFail.${name} PROPERTIES
        PASS_REGULAR_EXPRESSION "${expected_error}"
        RESOURCE_LOCK build_directory
    )
endfunction()

add_compile_fail_test(missing_overload "error: static assertion failed[^\n]*has no process")
add_compile_fail_test(wrong_return_type "error: static assertion failed[^\n]*must return std::map<int, std::any>")
add_compile_fail_test(wrong_trace_return_type "error: static assertion failed[^\n]*must return std::tuple")
