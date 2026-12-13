# Runs Cargo for kaixin-tip-ffi with MSBuild-injected MSVC/SDK environment
# variables stripped so rustc discovers matching host (x64) and target (x64/x86)
# Windows SDK libraries cleanly.

foreach(_var IN ITEMS
    LIB LIBPATH INCLUDE LINK _LINK_ Platform VSCMD_ARG_TGT_ARCH
    VCINSTALLDIR VCToolsInstallDir WindowsSdkDir UniversalCRTSdkDir
    UCRTVersion VisualStudioVersion RUSTFLAGS CARGO_ENCODED_RUSTFLAGS)
  unset(ENV{${_var}})
endforeach()

set(_path_entries "$ENV{PATH}")
set(_filtered "")
foreach(_dir IN LISTS _path_entries)
  if(NOT _dir MATCHES "VC[/\\\\]Tools[/\\\\]MSVC" AND NOT _dir MATCHES "Windows Kits[/\\\\]10[/\\\\]bin")
    list(APPEND _filtered "${_dir}")
  endif()
endforeach()
string(JOIN ";" _new_path ${_filtered})
set(ENV{PATH} "${_new_path}")

# Keep local paths out of Rust panic locations linked into the TIP and overlay.
# Cargo's encoded form preserves paths containing spaces as one argument.
set(_flags "-C" "target-feature=+crt-static")
function(remap_build_path path replacement)
  if("${path}" STREQUAL "")
    return()
  endif()
  get_filename_component(_root "${path}" ABSOLUTE BASE_DIR "${WORK_DIR}")
  string(REPLACE "/" "\\" _native "${_root}")
  list(APPEND _flags "--remap-path-prefix=${_root}=${replacement}"
                     "--remap-path-prefix=${_native}=${replacement}")
  set(_flags "${_flags}" PARENT_SCOPE)
endfunction()
remap_build_path("$ENV{USERPROFILE}" "/build/user")
remap_build_path("${WORK_DIR}" "/build/kaixin")
remap_build_path("$ENV{CARGO_HOME}" "/build/cargo")
remap_build_path("$ENV{RUSTUP_HOME}" "/build/rustup")
string(ASCII 31 _separator)
string(JOIN "${_separator}" _encoded ${_flags})
set(ENV{CARGO_ENCODED_RUSTFLAGS} "${_encoded}")

execute_process(
  COMMAND "${CARGO}" build --locked --offline --profile tip-ffi
          -p kaixin-tip-ffi --target "${TARGET}"
          --target-dir "${TARGET_DIR}"
  WORKING_DIRECTORY "${WORK_DIR}"
  RESULT_VARIABLE _rc
)
if(NOT _rc EQUAL 0)
  message(FATAL_ERROR "cargo build for kaixin-tip-ffi (${TARGET}) failed with exit code ${_rc}")
endif()
