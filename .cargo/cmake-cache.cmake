# Shared CMake settings for native host builds (libopus, transcribe.cpp,
# llama.cpp), loaded via `HOST_CMAKE_TOOLCHAIN_FILE` in `.cargo/config.toml`.
# Cross-compiles (such as Android NDK) keep their own toolchain file.

# On Windows with MSVC, CMake defaults to `/Zi` (external shared `.pdb` files),
# which breaks sccache/ccache with PDB locking errors. CMake 3.25+ CMP0141 lets
# us switch to `/Z7` (`Embedded`), storing debug info inside each `.obj` file
# so compiler caches work cleanly.
if(CMAKE_HOST_WIN32 OR WIN32)
    set(CMAKE_POLICY_DEFAULT_CMP0141 NEW)
    set(CMAKE_MSVC_DEBUG_INFORMATION_FORMAT "$<$<CONFIG:Debug,RelWithDebInfo>:Embedded>" CACHE STRING "" FORCE)
endif()

# Cache C and C++ object files with sccache (or ccache) when installed.
# `GGML_CCACHE=OFF` in `.cargo/config.toml` prevents ggml from also setting
# `RULE_LAUNCH_COMPILE`, which would double-wrap the compiler.
find_program(_MONDAY_COMPILER_CACHE NAMES sccache ccache)
if(_MONDAY_COMPILER_CACHE)
    if(NOT CMAKE_C_COMPILER_LAUNCHER)
        set(CMAKE_C_COMPILER_LAUNCHER "${_MONDAY_COMPILER_CACHE}" CACHE STRING "" FORCE)
    endif()
    if(NOT CMAKE_CXX_COMPILER_LAUNCHER)
        set(CMAKE_CXX_COMPILER_LAUNCHER "${_MONDAY_COMPILER_CACHE}" CACHE STRING "" FORCE)
    endif()
endif()
