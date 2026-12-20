# Development habitat for tomorrow_framework: a C++23 header-only library built
# with CMake, pulling Boost, fmt, glaze and Catch2 through CPM.cmake.
# Debian's CMake 3.31: Boost 1.86's CMake files don't configure with CMake 4.5.
FROM docker.io/library/buildpack-deps:trixie-curl

RUN sed -i 's|http://deb.debian.org|https://deb.debian.org|g' /etc/apt/sources.list.d/debian.sources \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential \
      clang-format \
      clang-tidy \
      cmake \
      gdb \
      git \
      ninja-build \
      xz-utils \
 && rm -rf /var/lib/apt/lists/*

# Prefetch the CPM dependencies into a shared source cache, so configuring the
# project needs no large downloads. The calls mirror the root CMakeLists.txt so
# CPM's cache keys match; a mismatch only means CPM downloads afresh.
ENV CPM_SOURCE_CACHE=/opt/cpm-cache
RUN mkdir -p /tmp/prefetch "$CPM_SOURCE_CACHE" \
 && cd /tmp/prefetch \
 && printf '%s\n' \
      'cmake_minimum_required(VERSION 3.28)' \
      'project(prefetch NONE)' \
      'file(DOWNLOAD https://github.com/cpm-cmake/CPM.cmake/releases/download/v0.38.3/CPM.cmake ${CMAKE_CURRENT_BINARY_DIR}/cmake/CPM.cmake EXPECTED_HASH SHA256=cc155ce02e7945e7b8967ddfaff0b050e958a723ef7aad3766d368940cb15494)' \
      'include(${CMAKE_CURRENT_BINARY_DIR}/cmake/CPM.cmake)' \
      'CPMAddPackage(NAME Boost VERSION 1.86.0 URL https://github.com/boostorg/boost/releases/download/boost-1.86.0/boost-1.86.0-cmake.tar.xz DOWNLOAD_ONLY YES)' \
      'CPMAddPackage(NAME fmt GITHUB_REPOSITORY fmtlib/fmt GIT_TAG 11.1.0 DOWNLOAD_ONLY YES)' \
      'CPMAddPackage(NAME glaze GITHUB_REPOSITORY stephenberry/glaze VERSION 7.0.2 DOWNLOAD_ONLY YES)' \
      'CPMAddPackage(NAME Catch2 GITHUB_REPOSITORY catchorg/Catch2 VERSION 3.4.0 DOWNLOAD_ONLY YES)' \
      > CMakeLists.txt \
 && cmake -S . -B build \
 && cd / && rm -rf /tmp/prefetch \
 && chmod -R a+rwX "$CPM_SOURCE_CACHE"

ENV CMAKE_GENERATOR=Ninja
