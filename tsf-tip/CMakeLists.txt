cmake_minimum_required(VERSION 3.20)
if(POLICY CMP0091)
  cmake_policy(SET CMP0091 NEW)
endif()
project(srf_tsf_tip LANGUAGES CXX)

include(CTest)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

if(MSVC)
  # Apply exploit mitigations consistently to the TIP, helpers and tests.
  add_compile_options(/GS /sdl /guard:cf)
  add_link_options(/DYNAMICBASE /NXCOMPAT /guard:cf /CETCOMPAT)
  if(CMAKE_SIZEOF_VOID_P EQUAL 8)
    add_link_options(/HIGHENTROPYVA)
  endif()
endif()

find_program(SRF_CARGO cargo REQUIRED)
if(CMAKE_SIZEOF_VOID_P EQUAL 8)
  set(SRF_RUST_TARGET x86_64-pc-windows-msvc)
  set(SRF_RUST_TARGET_ENV CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS)
else()
  set(SRF_RUST_TARGET i686-pc-windows-msvc)
  set(SRF_RUST_TARGET_ENV CARGO_TARGET_I686_PC_WINDOWS_MSVC_RUSTFLAGS)
endif()
set(SRF_TIP_FFI_TARGET_DIR "${CMAKE_CURRENT_BINARY_DIR}/rust-tip-ffi-target")
set(SRF_TIP_FFI_LIB "${SRF_TIP_FFI_TARGET_DIR}/${SRF_RUST_TARGET}/tip-ffi/kaixin_tip_ffi.lib")
file(GLOB_RECURSE SRF_TIP_FFI_RUST_SOURCES CONFIGURE_DEPENDS
  "${CMAKE_CURRENT_SOURCE_DIR}/../crates/kaixin-tip-ffi/src/*.rs"
  "${CMAKE_CURRENT_SOURCE_DIR}/../crates/kaixin-common/src/*.rs"
)
set(SRF_TIP_FFI_DEPENDS
  ${SRF_TIP_FFI_RUST_SOURCES}
  "${CMAKE_CURRENT_SOURCE_DIR}/../crates/kaixin-tip-ffi/Cargo.toml"
  "${CMAKE_CURRENT_SOURCE_DIR}/../crates/kaixin-common/Cargo.toml"
  "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml"
  "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.lock"
  "${CMAKE_CURRENT_SOURCE_DIR}/../VERSION"
  "${CMAKE_CURRENT_SOURCE_DIR}/../shared/engine_protocol_version.txt"
)
add_custom_command(OUTPUT "${SRF_TIP_FFI_LIB}"
  COMMAND "${CMAKE_COMMAND}"
          "-DCARGO=${SRF_CARGO}"
          "-DTARGET=${SRF_RUST_TARGET}"
          "-DTARGET_ENV=${SRF_RUST_TARGET_ENV}"
          "-DTARGET_DIR=${SRF_TIP_FFI_TARGET_DIR}"
          "-DWORK_DIR=${CMAKE_CURRENT_SOURCE_DIR}/.."
          -P "${CMAKE_CURRENT_SOURCE_DIR}/build_tip_ffi.cmake"
  WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
  DEPENDS ${SRF_TIP_FFI_DEPENDS}
          "${CMAKE_CURRENT_SOURCE_DIR}/build_tip_ffi.cmake"
  VERBATIM)
add_custom_target(kaixin_tip_ffi_build DEPENDS "${SRF_TIP_FFI_LIB}")
set(SRF_TIP_FFI_LIBS "${SRF_TIP_FFI_LIB}" bcrypt ntdll userenv advapi32 crypt32 ws2_32)

add_library(srf_tip_shared STATIC
  src/candidate_accessibility.cpp
  src/candidate_input_pane.cpp
  src/candidate_overlay_placement.cpp
  src/candidate_window.cpp
  src/candidate_window_animation.cpp
  src/candidate_window_interaction.cpp
  src/ime_config.cpp
)
target_include_directories(srf_tip_shared PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_compile_definitions(srf_tip_shared PUBLIC UNICODE _UNICODE)
add_dependencies(srf_tip_shared kaixin_tip_ffi_build)
target_link_libraries(srf_tip_shared PRIVATE ${SRF_TIP_FFI_LIBS}
  ole32 oleaut32 uuid advapi32 d2d1 dwmapi dwrite user32 shell32 gdi32
  uiautomationcore msimg32
)
if(MSVC)
  set_property(TARGET srf_tip_shared PROPERTY
    MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
  target_compile_options(srf_tip_shared PRIVATE /W4 /EHsc /utf-8)
  target_link_options(srf_tip_shared INTERFACE $<$<CONFIG:Debug>:/NODEFAULTLIB:libcmt>)
endif()

if(BUILD_TESTING)
  add_library(srf_background_worker_test_dll SHARED tests/background_worker_dll.cpp)
  target_include_directories(srf_background_worker_test_dll PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  add_executable(srf_background_worker_tests tests/background_worker_tests.cpp)
  add_dependencies(srf_background_worker_tests srf_background_worker_test_dll)
  target_link_libraries(srf_background_worker_tests PRIVATE ole32)
  if(MSVC)
    target_compile_options(srf_background_worker_test_dll PRIVATE /EHsc /utf-8)
  endif()
  add_test(NAME srf_background_worker_tests COMMAND srf_background_worker_tests $<TARGET_FILE:srf_background_worker_test_dll>)
  add_executable(srf_policy_tests
    tests/policy_tests.cpp
  )
  target_include_directories(srf_policy_tests PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_compile_definitions(srf_policy_tests PRIVATE UNICODE _UNICODE)
  if(MSVC)
    set_property(TARGET srf_policy_tests PROPERTY
      MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
    target_compile_options(srf_policy_tests PRIVATE /W4 /EHsc /utf-8)
  endif()
  add_test(NAME srf_policy_tests COMMAND srf_policy_tests)
  add_executable(srf_game_config_tests tests/game_config_tests.cpp)
  target_link_libraries(srf_game_config_tests PRIVATE srf_tip_shared)
  if(MSVC)
    set_property(TARGET srf_game_config_tests PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
    target_compile_options(srf_game_config_tests PRIVATE /W4 /EHsc /utf-8)
  endif()
  add_test(NAME srf_game_config_tests COMMAND srf_game_config_tests)
  add_executable(srf_security_io_tests tests/security_io_tests.cpp)
  target_include_directories(srf_security_io_tests PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_compile_definitions(srf_security_io_tests PRIVATE UNICODE _UNICODE)
  add_dependencies(srf_security_io_tests kaixin_tip_ffi_build)
  target_link_libraries(srf_security_io_tests PRIVATE ${SRF_TIP_FFI_LIBS})
  if(MSVC)
    set_property(TARGET srf_security_io_tests PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
    target_compile_options(srf_security_io_tests PRIVATE /W4 /EHsc /utf-8)
    target_link_options(srf_security_io_tests PRIVATE $<$<CONFIG:Debug>:/NODEFAULTLIB:libcmt>)
  endif()
  add_test(NAME srf_security_io_tests COMMAND srf_security_io_tests)
endif()

set(SRF_APP_VERSION "dev")
set(SRF_PROTOCOL_FILE "${CMAKE_CURRENT_SOURCE_DIR}/../shared/engine_protocol_version.txt")
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${SRF_PROTOCOL_FILE}")
file(READ "${SRF_PROTOCOL_FILE}" SRF_ENGINE_PROTOCOL_VERSION)
string(STRIP "${SRF_ENGINE_PROTOCOL_VERSION}" SRF_ENGINE_PROTOCOL_VERSION)
if(NOT SRF_ENGINE_PROTOCOL_VERSION MATCHES "^[1-9][0-9]*$")
  message(FATAL_ERROR "Invalid engine protocol version")
endif()

add_executable(srf_release_probe tests/release_probe.cpp)
target_compile_definitions(srf_release_probe PRIVATE UNICODE _UNICODE)
if(MSVC)
  set_property(TARGET srf_release_probe PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
  target_compile_options(srf_release_probe PRIVATE /W4 /EHsc /utf-8)
endif()

set(SRF_VERSION_FILE "${CMAKE_CURRENT_SOURCE_DIR}/../VERSION")
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${SRF_VERSION_FILE}")
if(EXISTS "${SRF_VERSION_FILE}")
  file(READ "${SRF_VERSION_FILE}" SRF_APP_VERSION_FILE)
  string(STRIP "${SRF_APP_VERSION_FILE}" SRF_APP_VERSION)
endif()

set(SRF_GIT_COMMIT "unknown")
execute_process(
  COMMAND git rev-parse --short=12 HEAD
  WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
  OUTPUT_VARIABLE SRF_GIT_COMMIT_OUT
  ERROR_QUIET
  OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(SRF_GIT_COMMIT_OUT)
  set(SRF_GIT_COMMIT "${SRF_GIT_COMMIT_OUT}")
endif()

set(SRF_GIT_DIRTY 0)
execute_process(
  COMMAND git status --porcelain
  WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
  OUTPUT_VARIABLE SRF_GIT_STATUS_OUT
  ERROR_QUIET
  OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(SRF_GIT_STATUS_OUT)
  set(SRF_GIT_DIRTY 1)
endif()

# Re-run configure when HEAD moves so SRF_GIT_COMMIT is re-stamped even when
# no C++ source changed (same pattern as the VERSION CONFIGURE_DEPENDS above).
execute_process(
  COMMAND git rev-parse --absolute-git-dir
  WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
  OUTPUT_VARIABLE SRF_GIT_DIR_ABS
  ERROR_QUIET
  OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(SRF_GIT_DIR_ABS AND EXISTS "${SRF_GIT_DIR_ABS}/HEAD")
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS
    "${SRF_GIT_DIR_ABS}/HEAD")
endif()

add_library(srf_tsf_tip SHARED
  src/dllmain.cpp
  src/factory.cpp
  src/guids.cpp
  src/game_focus_probe.cpp
  src/candidate_overlay_client.cpp
  src/candidate_ui.cpp
  src/composition_sink.cpp
  src/pinyin_stub.cpp
  src/privacy_sensitive_context.cpp
  src/srf_tip_candidates.cpp
  src/srf_tip_commit.cpp
  src/srf_tip_deferred_refresh.cpp
  src/srf_tip_display_attribute.cpp
  src/srf_tip_internal.cpp
  src/srf_tip_key_input.cpp
  src/srf_tip_lifecycle.cpp
  src/srf_tip_modes_config.cpp
  src/srf_tip_ui_composition.cpp
  src/key_sink.cpp
  src/notification_window.cpp
  src/thread_mgr_sink.cpp
  src/text_edit_sink.cpp
  src/register.cpp
)

# Version stamping only changes the bridge translation unit.
set_property(SOURCE src/pinyin_stub.cpp APPEND PROPERTY COMPILE_DEFINITIONS
  SRF_APP_VERSION="${SRF_APP_VERSION}"
  SRF_GIT_COMMIT="${SRF_GIT_COMMIT}"
  SRF_GIT_DIRTY=${SRF_GIT_DIRTY}
  SRF_ENGINE_PROTOCOL_VERSION=${SRF_ENGINE_PROTOCOL_VERSION}
)

if(MSVC)
  set_property(TARGET srf_tsf_tip PROPERTY
    MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
endif()

target_link_libraries(srf_tsf_tip PRIVATE srf_tip_shared crypt32)

if(BUILD_TESTING)
  # This executable compiles the real bridge with a test-only entry point.
  # It is run separately against an isolated helper after the real idle timeout.
  add_executable(srf_idle_recovery_probe tests/idle_recovery_probe.cpp src/pinyin_stub.cpp)
  target_include_directories(srf_idle_recovery_probe PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_compile_definitions(srf_idle_recovery_probe PRIVATE UNICODE _UNICODE SRF_IDLE_RECOVERY_TEST)
  add_dependencies(srf_idle_recovery_probe kaixin_tip_ffi_build)
  target_link_libraries(srf_idle_recovery_probe PRIVATE ${SRF_TIP_FFI_LIBS} ole32 advapi32 crypt32 user32 shell32)
  if(MSVC)
    set_property(TARGET srf_idle_recovery_probe PROPERTY
      MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
    target_compile_options(srf_idle_recovery_probe PRIVATE /W3 /EHsc /utf-8)
    target_link_options(srf_idle_recovery_probe PRIVATE $<$<CONFIG:Debug>:/NODEFAULTLIB:libcmt>)
  endif()
endif()

if(MSVC)
  target_compile_options(srf_tsf_tip PRIVATE /W3 /EHsc /utf-8)
  target_link_libraries(srf_tsf_tip PRIVATE delayimp)
  target_link_options(srf_tsf_tip PRIVATE
    "/DEF:${CMAKE_CURRENT_SOURCE_DIR}/srf_tsf_tip.def"
    /DELAYLOAD:d2d1.dll
    /DELAYLOAD:dwrite.dll)
endif()

add_executable(srf_ime_overlay WIN32 src/candidate_overlay_main.cpp)
target_link_libraries(srf_ime_overlay PRIVATE srf_tip_shared)

if(MSVC)
  set_property(TARGET srf_ime_overlay PROPERTY
    MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
  target_compile_options(srf_ime_overlay PRIVATE /W3 /EHsc /utf-8)
endif()

if(BUILD_TESTING)
  add_executable(srf_candidate_window_tests tests/candidate_window_tests.cpp)
  target_link_libraries(srf_candidate_window_tests PRIVATE srf_tip_shared)
  if(MSVC)
    set_property(TARGET srf_candidate_window_tests PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
    target_compile_options(srf_candidate_window_tests PRIVATE /W4 /EHsc /utf-8)
  endif()
  add_test(NAME srf_candidate_window_tests COMMAND srf_candidate_window_tests)
  add_dependencies(srf_candidate_window_tests srf_tsf_tip)
  set_tests_properties(srf_candidate_window_tests PROPERTIES TIMEOUT 30 RUN_SERIAL TRUE)
  add_custom_target(kaixin_check_targets DEPENDS
    srf_tsf_tip srf_ime_overlay srf_release_probe
    srf_background_worker_tests srf_policy_tests srf_game_config_tests
    srf_security_io_tests srf_candidate_window_tests)
endif()
