# Shared CMake settings for native host builds (libopus, transcribe.cpp,
# llama.cpp), loaded via `HOST_CMAKE_TOOLCHAIN_FILE` in `.cargo/config.toml`.
# Cross-compiles (such as Android NDK) keep their own toolchain file.

# Preserve any user-provided toolchain file (for example vcpkg on Windows).
if(DEFINED ENV{CMAKE_TOOLCHAIN_FILE} AND NOT "$ENV{CMAKE_TOOLCHAIN_FILE}" STREQUAL "")
    get_filename_component(_MONDAY_USER_TC "$ENV{CMAKE_TOOLCHAIN_FILE}" REALPATH)
    get_filename_component(_MONDAY_SELF_TC "${CMAKE_CURRENT_LIST_FILE}" REALPATH)
    if(NOT _MONDAY_USER_TC STREQUAL _MONDAY_SELF_TC)
        include("${_MONDAY_USER_TC}")
    endif()
endif()

# Setting `CMAKE_TOOLCHAIN_FILE` stops `cmake-rs` from passing explicit
# `-DCMAKE_{C,CXX}_COMPILER` paths. Re-pin the host compiler here when unset so
# Ninja on Windows MSVC cannot accidentally pick `gcc` or `clang` from PATH,
# and Unix builds still honor `HOST_CC` / `HOST_CXX`.
if(CMAKE_HOST_WIN32 AND "$ENV{CARGO_CFG_TARGET_ENV}" STREQUAL "msvc")
    if(NOT DEFINED CMAKE_C_COMPILER AND NOT DEFINED ENV{CC})
        set(CMAKE_C_COMPILER "cl")
    endif()
    if(NOT DEFINED CMAKE_CXX_COMPILER AND NOT DEFINED ENV{CXX})
        set(CMAKE_CXX_COMPILER "cl")
    endif()
elseif(NOT CMAKE_HOST_WIN32)
    if(NOT DEFINED CMAKE_C_COMPILER AND NOT DEFINED ENV{CC} AND DEFINED ENV{HOST_CC} AND NOT "$ENV{HOST_CC}" STREQUAL "")
        set(CMAKE_C_COMPILER "$ENV{HOST_CC}")
    endif()
    if(NOT DEFINED CMAKE_CXX_COMPILER AND NOT DEFINED ENV{CXX} AND DEFINED ENV{HOST_CXX} AND NOT "$ENV{HOST_CXX}" STREQUAL "")
        set(CMAKE_CXX_COMPILER "$ENV{HOST_CXX}")
    endif()
endif()

# On Windows with MSVC, CMake defaults to `/Zi` (external shared `.pdb` files),
# which breaks sccache/ccache with PDB locking errors. Switching to `/Z7`
# (`Embedded`) stores debug info inside each `.obj` file. This applies to
# projects whose `cmake_minimum_required` enables CMP0141 (llama.cpp uses
# 3.14...3.28); transcribe.cpp and libopus always build Release (no `/Zi`).
if(CMAKE_HOST_WIN32)
    set(CMAKE_MSVC_DEBUG_INFORMATION_FORMAT "$<$<CONFIG:Debug,RelWithDebInfo>:Embedded>" CACHE STRING "" FORCE)
endif()

# Cache C and C++ object files with sccache (or ccache) when installed.
# Honoring both `CMAKE_*_COMPILER_LAUNCHER` and `ENV{CMAKE_*_COMPILER_LAUNCHER}`
# lets developers override the launcher or set it to "" to disable caching.
# Note: on Windows, CMake only applies compiler launchers with Ninja (or
# Makefiles); Visual Studio (MSBuild) ignores them.
if((NOT DEFINED CMAKE_C_COMPILER_LAUNCHER AND NOT DEFINED ENV{CMAKE_C_COMPILER_LAUNCHER})
   OR (NOT DEFINED CMAKE_CXX_COMPILER_LAUNCHER AND NOT DEFINED ENV{CMAKE_CXX_COMPILER_LAUNCHER}))
    find_program(_MONDAY_COMPILER_CACHE NAMES sccache ccache)
    if(_MONDAY_COMPILER_CACHE)
        if(NOT DEFINED CMAKE_C_COMPILER_LAUNCHER AND NOT DEFINED ENV{CMAKE_C_COMPILER_LAUNCHER})
            set(CMAKE_C_COMPILER_LAUNCHER "${_MONDAY_COMPILER_CACHE}" CACHE STRING "" FORCE)
        endif()
        if(NOT DEFINED CMAKE_CXX_COMPILER_LAUNCHER AND NOT DEFINED ENV{CMAKE_CXX_COMPILER_LAUNCHER})
            set(CMAKE_CXX_COMPILER_LAUNCHER "${_MONDAY_COMPILER_CACHE}" CACHE STRING "" FORCE)
        endif()
    endif()
    unset(_MONDAY_COMPILER_CACHE CACHE)
endif()
