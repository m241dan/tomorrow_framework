add_executable(tmrw tmrw/main.cpp)
target_link_libraries(tmrw PRIVATE tomorrow_framework::tomorrow_framework)
set_target_properties(tmrw PROPERTIES RUNTIME_OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/bin)

if(BUILD_TESTING)
    # Runs `tmrw <args>` and checks both the exit code and that the output matches a regular expression.
    function(add_tmrw_test name exit_code output)
        add_test(NAME Tmrw.${name}
            COMMAND ${CMAKE_COMMAND} "-DEXIT_CODE=${exit_code}" "-DOUTPUT=${output}" -P ${CMAKE_CURRENT_SOURCE_DIR}/expect.cmake
                -- $<TARGET_FILE:tmrw> ${ARGN}
        )
    endfunction()

    set(graphs ${CMAKE_CURRENT_SOURCE_DIR}/test_graphs)
    add_tmrw_test(ValidGraph 0 "is valid" validate ${PROJECT_SOURCE_DIR}/examples/graph.json)
    add_tmrw_test(ValidGraphAsJson 0 "^{\"valid\":true,\"errors\":\\[\\]}" validate ${PROJECT_SOURCE_DIR}/examples/graph.json --json)
    add_tmrw_test(UnknownChannel 1 "/modules/0/inputs/0: No channel is named \"tikcs\"" validate ${graphs}/unknown_channel.json)
    add_tmrw_test(UnknownChannelAsJson 1 "\"code\":\"unknown_channel\"" validate ${graphs}/unknown_channel.json --json)
    add_tmrw_test(UnknownKey 1 "\"code\":\"parse_error\".*unknown_key" validate ${graphs}/unknown_key.json --json)
    add_tmrw_test(MissingFile 2 "Can't read" validate no_such_file.json)
    add_tmrw_test(MissingFileAsJson 2 "\"code\":\"unreadable_file\"" validate no_such_file.json --json)
    add_tmrw_test(UnknownOption 2 "Usage:" validate ${PROJECT_SOURCE_DIR}/examples/graph.json --jsno)
    add_tmrw_test(Schema 0 "thread_pool_size" schema)
    add_tmrw_test(Help 0 "Usage:" --help)
    add_tmrw_test(NoArguments 2 "Usage:")
endif()
