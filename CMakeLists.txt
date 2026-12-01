cmake_minimum_required(VERSION 4.3)
include(cmake/ElgBootstrap.cmake)
project(Elegance VERSION 0.1.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# C++23 mode alone does not guarantee the standard library provides these APIs (Xcode 16).
include(CheckCXXSourceCompiles)
set(elg_jthread_check [=[
    #include <condition_variable>
    #include <mutex>
    #include <stop_token>
    #include <thread>
    int main() {
        std::condition_variable_any ready;
        std::mutex mutex;
        std::jthread worker([&](std::stop_token stop) {
            std::unique_lock lock(mutex);
            ready.wait(lock, stop, [] { return false; });
        });
        worker.request_stop();
    }
]=])
check_cxx_source_compiles("${elg_jthread_check}" ELG_HAVE_JTHREAD)
# libc++ 19 has them only under -fexperimental-library, which the build then adds itself, also to
# what links Elegance (ELGSPEC-0006.R14).
set(ELG_LIBCXX_EXPERIMENTAL OFF)
if (NOT ELG_HAVE_JTHREAD)
    check_cxx_source_compiles("#include <version>\n#ifndef _LIBCPP_VERSION\n#error\n#endif\nint main() {}" ELG_LIBCXX)
    if (ELG_LIBCXX)
        set(CMAKE_REQUIRED_FLAGS -fexperimental-library)
        set(CMAKE_REQUIRED_LINK_OPTIONS -fexperimental-library)
        check_cxx_source_compiles("${elg_jthread_check}" ELG_HAVE_JTHREAD_EXPERIMENTAL)
        unset(CMAKE_REQUIRED_FLAGS)
        unset(CMAKE_REQUIRED_LINK_OPTIONS)
        if (ELG_HAVE_JTHREAD_EXPERIMENTAL)
            set(ELG_LIBCXX_EXPERIMENTAL ON)
            set(ELG_HAVE_JTHREAD ON)
            add_compile_options($<$<COMPILE_LANGUAGE:CXX>:-fexperimental-library>)
            add_link_options(-fexperimental-library)
        endif ()
    endif ()
endif ()
if (NOT ELG_HAVE_JTHREAD)
    message(FATAL_ERROR
        "Elegance requires std::jthread, std::stop_token, and stop-aware condition variables. "
        "On macOS, select Xcode 26 or later with xcode-select (Xcode 16's libc++ is insufficient).")
endif ()

# Sanitizers, on Linux and macOS (ELGSPEC-0006.R7): AddressSanitizer with UndefinedBehaviorSanitizer,
# or ThreadSanitizer. Both apply to everything this project builds; a TSan build also needs its
# dependencies instrumented, which the *-tsan triplets the tsan presets pick do. A UBSan report
# stops the program, so it fails the test that triggered it.
set(ELG_SANITIZER "" CACHE STRING "Build with a sanitizer: address (with undefined behavior), thread, or empty")
set_property(CACHE ELG_SANITIZER PROPERTY STRINGS "" address thread)
if (ELG_SANITIZER AND MSVC)
    message(FATAL_ERROR "ELG_SANITIZER is for Linux and macOS builds")
endif ()
# The libFuzzer targets in fuzz/ (ELGSPEC-0005.R16): Clang, under AddressSanitizer and UBSan, with
# everything built instrumented for the fuzzer's coverage. Static builds only: the targets call
# Elegance's internals.
option(ELG_FUZZ "Build the libFuzzer targets in fuzz/ (Clang; AddressSanitizer and UBSan; a static build)" OFF)
if (ELG_FUZZ)
    if (NOT CMAKE_CXX_COMPILER_ID MATCHES "Clang" OR MSVC)
        message(FATAL_ERROR "ELG_FUZZ needs Clang, for libFuzzer")
    endif ()
    if (ELG_SANITIZER STREQUAL "thread")
        message(FATAL_ERROR "ELG_FUZZ builds with AddressSanitizer and UBSan; leave ELG_SANITIZER empty or address")
    endif ()
    add_compile_options(-fsanitize=fuzzer-no-link)
endif ()
if (ELG_SANITIZER STREQUAL "address" OR ELG_FUZZ)
    add_compile_options(-fsanitize=address,undefined -fno-sanitize-recover=undefined -fno-omit-frame-pointer)
    add_link_options(-fsanitize=address,undefined)
elseif (ELG_SANITIZER STREQUAL "thread")
    add_compile_options(-fsanitize=thread)
    add_link_options(-fsanitize=thread)
elseif (ELG_SANITIZER)
    message(FATAL_ERROR "ELG_SANITIZER is \"${ELG_SANITIZER}\"; use address, thread, or leave it empty")
endif ()

list(APPEND CMAKE_MODULE_PATH "${PROJECT_SOURCE_DIR}/cmake")
include(ElgWarnings)
include(EleganceHotReload)
include(EleganceApplication)

# Dependencies come from vcpkg.json (manifest mode). In classic mode vcpkg ignores the manifest
# and find_package() fails later with a less helpful message.
if (DEFINED VCPKG_MANIFEST_MODE AND NOT VCPKG_MANIFEST_MODE)
    message(FATAL_ERROR
            "vcpkg is running in classic mode (VCPKG_MANIFEST_MODE=OFF), so the dependencies in "
            "vcpkg.json aren't installed. Configure with a preset from CMakePresets.json / "
            "CMakeUserPresets.json (e.g. `cmake --preset windows-debug`), or in CLion enable a preset "
            "profile and turn off vcpkg's integration into other CMake profiles.")
endif ()

# vcpkg's *-static triplets (x64-windows-static) link every dependency statically, the C runtime
# included (/MT): an app is then one executable. Elegance and the apps use the same runtime, and
# Elegance is static too: its API passes std types, which a DLL with its own runtime can't share.
# (*-static-md triplets keep the shared runtime.)
set(ELG_STATIC_RUNTIME OFF)
if (MSVC AND VCPKG_TARGET_TRIPLET MATCHES "-static$")
    set(ELG_STATIC_RUNTIME ON)
    if (NOT DEFINED CMAKE_MSVC_RUNTIME_LIBRARY)
        set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
    endif ()
endif ()

if (ELG_STATIC_RUNTIME)
    set(elg_shared_default OFF)
else ()
    set(elg_shared_default ON)
endif ()
option(ELG_BUILD_SHARED "Build Elegance as a shared library (OFF: static, linked into each app; no hot reload)"
       ${elg_shared_default})
if (ELG_STATIC_RUNTIME AND ELG_BUILD_SHARED)
    message(FATAL_ERROR "The ${VCPKG_TARGET_TRIPLET} triplet links the C runtime statically, so Elegance must be "
                        "static too (ELG_BUILD_SHARED=OFF): its API passes std types between modules.")
endif ()
option(ELG_BUILD_SANDBOX "Build the sandbox test app"         ${PROJECT_IS_TOP_LEVEL})
option(ELG_ICONS         "Embed the built-in icon set (Phosphor, MIT): regular, bold, fill (~1.4 MB)" ON)
option(ELG_ICONS_EXTRA_WEIGHTS "Also embed Phosphor's thin, light, and duotone styles (~1.6 MB)" ON)
option(ELG_BUILD_TESTS   "Build the unit tests (needs the vcpkg \"tests\" feature)" ${PROJECT_IS_TOP_LEVEL})
option(ELG_ACCESSIBILITY "Screen reader support through AccessKit (vcpkg's accesskit-c)" ON)
option(ELG_ACCESSKIT_SHARED "Link AccessKit's shared library instead of its static one (needed by Rust apps)" OFF)
option(ELG_STATIC_EXPORTS "Static build only: keep ELG_API exported, for linking into a shared library that re-exports it"
       OFF)
option(ELG_C_API "Compile the C API (c/), so a change that breaks it fails the build" ${PROJECT_IS_TOP_LEVEL})
option(ELG_INSPECTOR "The inspector, the developer tool that F12 opens (App::inspector() can still switch it off); off leaves its code out of the library" ON)
option(ELG_TRACY "Build for the Tracy profiler, which collects once a profiler connects (needs the vcpkg \"profiling\" feature)"
       OFF)
if (ELG_TRACY)
    # Frame pointers, so that Tracy's call-stack sampling can walk Elegance's functions.
    add_compile_options("$<IF:$<C_COMPILER_ID:MSVC>,/Oy-,-fno-omit-frame-pointer>")
endif ()
if (ELG_FUZZ AND ELG_BUILD_SHARED)
    message(FATAL_ERROR "ELG_FUZZ needs a static build (ELG_BUILD_SHARED=OFF)")
endif ()

# Put the library and every executable in one folder so the apps find the DLLs on Windows.
if (PROJECT_IS_TOP_LEVEL)
    set(CMAKE_RUNTIME_OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/bin)
    set(CMAKE_LIBRARY_OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/bin)
    set(CMAKE_ARCHIVE_OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/lib)
endif ()

add_subdirectory(src)

# The C API as Elegance's own builds see it: compiled, not linked into anything (c/CMakeLists.txt
# builds the shared library bindings use).
if (ELG_C_API)
    add_library(elegance_c_api OBJECT c/core.cpp c/views.cpp c/ext.cpp c/platform.cpp c/styles.cpp c/embed.cpp)
    target_link_libraries(elegance_c_api PRIVATE elegance)
    elegance_c_api_warnings(elegance_c_api)
    if (MSVC)
        target_compile_definitions(elegance_c_api PRIVATE NOMINMAX)
        target_compile_options(elegance_c_api PRIVATE /EHsc /permissive- /utf-8 /Zc:__cplusplus /bigobj)
    endif ()
endif ()

if (ELG_BUILD_SANDBOX)
    add_subdirectory(apps/sandbox)
    if (ELG_BUILD_SHARED) # the hot reload host
        add_subdirectory(apps/preview)
    endif ()
endif ()

if (ELG_BUILD_TESTS)
    enable_testing()
    add_subdirectory(tests)
endif ()

if (ELG_FUZZ)
    add_subdirectory(fuzz)
endif ()
