cmake_minimum_required(VERSION 3.16)

# バージョンは Cargo.toml に合わせる
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS Cargo.toml)
file(STRINGS Cargo.toml version_line REGEX "^version = " LIMIT_COUNT 1)
string(REGEX MATCH "[0-9.]+" version "${version_line}")
project(fcitx5-akaza VERSION ${version} LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE RelWithDebInfo)
endif()

find_package(Fcitx5Core 5.0.11 REQUIRED)
find_package(PkgConfig REQUIRED)
pkg_check_modules(DBUS REQUIRED IMPORTED_TARGET dbus-1)
include(GNUInstallDirs)
include("${FCITX_INSTALL_CMAKECONFIG_DIR}/Fcitx5Utils/Fcitx5CompilerSettings.cmake")

# --- Rust ---
set(CARGO_PROFILE "release" CACHE STRING "Rust のビルドに使う cargo のプロファイル")
set(CARGO_TARGET_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../target" CACHE PATH "cargo の出力先")
if(CARGO_PROFILE STREQUAL "dev")
    set(cargo_output "${CARGO_TARGET_DIR}/debug")
else()
    set(cargo_output "${CARGO_TARGET_DIR}/${CARGO_PROFILE}")
endif()
find_program(CARGO cargo REQUIRED)
add_custom_target(akaza_rust ALL
    COMMAND ${CMAKE_COMMAND} -E env "CARGO_TARGET_DIR=${CARGO_TARGET_DIR}"
            ${CARGO} build --profile ${CARGO_PROFILE} -p fcitx5-akaza
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/.."
    BYPRODUCTS "${cargo_output}/libfcitx5_akaza.a"
    USES_TERMINAL
)

# --- アドオン ---
set(cache_builder "${CMAKE_INSTALL_FULL_LIBEXECDIR}/fcitx5-akaza-build-cache")
add_library(akaza MODULE addon/engine.cpp)
add_dependencies(akaza akaza_rust)
set_target_properties(akaza PROPERTIES PREFIX "")
target_compile_definitions(akaza PRIVATE AKAZA_CACHE_BUILDER="${cache_builder}")
target_link_libraries(akaza PRIVATE
    Fcitx5::Core "${cargo_output}/libfcitx5_akaza.a" PkgConfig::DBUS dl m pthread)
# fcitx5 やほかのアドオンと混ざらないように、Rust 側のシンボルを外に見せない
target_link_options(akaza PRIVATE "LINKER:--exclude-libs,ALL" "LINKER:--gc-sections")

configure_file(addon/addon.conf.in addon.conf @ONLY)
install(TARGETS akaza DESTINATION "${FCITX_INSTALL_ADDONDIR}")
install(PROGRAMS "${cargo_output}/fcitx5-akaza-build-cache"
        DESTINATION "${CMAKE_INSTALL_LIBEXECDIR}")
install(FILES "${CMAKE_CURRENT_BINARY_DIR}/addon.conf"
        DESTINATION "${FCITX_INSTALL_PKGDATADIR}/addon" RENAME akaza.conf)
install(FILES addon/inputmethod.conf
        DESTINATION "${FCITX_INSTALL_PKGDATADIR}/inputmethod" RENAME akaza.conf)
install(FILES ../ibus-akaza/akaza.svg
        DESTINATION "${CMAKE_INSTALL_DATADIR}/icons/hicolor/scalable/apps"
        RENAME fcitx-akaza.svg)
