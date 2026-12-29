# Each test can pull in the full Rust runtime. Keep compilation parallel while limiting peak linker memory.
set_property(GLOBAL APPEND PROPERTY JOB_POOLS kodosi_test_links=2)
set(CMAKE_JOB_POOL_LINK kodosi_test_links)

function(kodosi_test name source)
    qt_add_executable(${name} ${source})
    target_link_libraries(${name} PRIVATE
        kodosi-application kodosi-desktop-integration kodosi-terminal-kernel
        kodosi-ghostty-vt Qt6::Test Qt6::Widgets Qt6::QuickControls2)
    add_test(NAME ${name} COMMAND ${name})
    set_tests_properties(${name} PROPERTIES
        ENVIRONMENT "${KODOSI_TEST_ENVIRONMENT}"
        ENVIRONMENT_MODIFICATION "${KODOSI_TEST_ENVIRONMENT_MODIFICATION}"
        TIMEOUT 60)
endfunction()

qt_add_executable(kodosi-runtime-tests tst_runtime_bridge.cpp RuntimeApiFixture.cpp)
target_link_libraries(kodosi-runtime-tests PRIVATE kodosi-runtime Kodosi::RustRuntime Qt6::Test)
add_test(NAME kodosi-runtime-tests COMMAND kodosi-runtime-tests)
set_tests_properties(kodosi-runtime-tests PROPERTIES
    ENVIRONMENT_MODIFICATION "${KODOSI_TEST_ENVIRONMENT_MODIFICATION}")

kodosi_test(kodosi-workspace-tests tst_workspace.cpp)
target_compile_definitions(kodosi-workspace-tests PRIVATE
    KODOSI_CONTRACT="${CMAKE_CURRENT_SOURCE_DIR}/../../../protocol/desktop-runtime.json")
kodosi_test(kodosi-canvas-model-tests tst_canvas_model.cpp)
target_link_libraries(kodosi-canvas-model-tests PRIVATE kodosi-canvas-web Kodosi::RustRuntime)
set(KODOSI_PICTURE_FIXTURES "${CMAKE_CURRENT_SOURCE_DIR}/../../../runtime/src/files/fixtures")
kodosi_test(kodosi-terminal-chat-tests tst_terminal_chat.cpp)
target_link_libraries(kodosi-terminal-chat-tests PRIVATE Kodosi::RustRuntime)
target_compile_definitions(kodosi-terminal-chat-tests PRIVATE
    KODOSI_PICTURE_FIXTURES="${KODOSI_PICTURE_FIXTURES}"
    KODOSI_CHAT_FIXTURES="${CMAKE_CURRENT_SOURCE_DIR}/../../../runtime/src/chat/fixtures/clients"
)
kodosi_test(kodosi-desktop-file-integration-tests tst_desktop_file_integration.cpp)
kodosi_test(kodosi-application-lifecycle-model-tests tst_application_lifecycle_model.cpp)
kodosi_test(kodosi-terminal-kernel-tests tst_terminal_kernel.cpp)
target_link_libraries(kodosi-terminal-kernel-tests PRIVATE Kodosi::RustRuntime)
target_compile_definitions(kodosi-terminal-kernel-tests PRIVATE KODOSI_PICTURE_FIXTURES="${KODOSI_PICTURE_FIXTURES}")
kodosi_test(kodosi-session-notifications-tests tst_session_notifications.cpp)
kodosi_test(kodosi-type-ahead-tests tst_type_ahead.cpp)
target_compile_definitions(kodosi-type-ahead-tests PRIVATE
    KODOSI_SHELL_QML="${CMAKE_CURRENT_SOURCE_DIR}/../src/qml/Shell")
if(WIN32)
    kodosi_test(kodosi-package-update-tests tst_package_update.cpp)
endif()
