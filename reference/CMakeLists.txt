cmake_minimum_required(VERSION 3.10)

project(unhfs VERSION 0.1 LANGUAGES C)

include(CheckIncludeFile)
check_include_file(iconv.h HAVE_ICONV_H)

if(NOT HAVE_ICONV_H)
    message(FATAL_ERROR "--nonenglish requires iconv.h")
endif()

add_compile_definitions(_POSIX_C_SOURCE=200809L)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)

add_executable(unhfs
    src/main.c
    src/cli.c
    src/util.c
    src/extract.c
    src/walk.c
    src/pattern.c

    src/libhfs_bridge.c
    src/json_logger.c
    src/json_file_tree.c
    src/macroman.c
    src/macenc.c
    src/macenc_tables.c

    src/hfs_image.c
)

target_include_directories(unhfs PRIVATE src src/libhfs)

# Build bundled libhfs from sources in src/libhfs
add_library(libhfs STATIC
    "${CMAKE_SOURCE_DIR}/src/libhfs/block.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/btree.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/data.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/file.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/hfs.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/low.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/medium.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/memcmp.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/node.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/os.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/record.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/version.c"
    "${CMAKE_SOURCE_DIR}/src/libhfs/volume.c"
)

target_include_directories(libhfs PUBLIC "${CMAKE_SOURCE_DIR}/src/libhfs")
target_compile_definitions(libhfs PRIVATE HAVE_CONFIG_H)

target_link_libraries(unhfs PRIVATE libhfs)


install(TARGETS unhfs DESTINATION bin)

# Synthetic test disks: mkdisks ../tests/disks (see ../tests/mkdisks.c).
add_executable(mkdisks EXCLUDE_FROM_ALL
    ${CMAKE_SOURCE_DIR}/../tests/mkdisks.c
    src/macenc.c
    src/macenc_tables.c
)
target_include_directories(mkdisks PRIVATE src src/libhfs)
target_link_libraries(mkdisks PRIVATE libhfs)
