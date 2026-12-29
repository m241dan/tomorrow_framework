#!/bin/sh
# usage: build.sh <folder with the unpacked boost-1.93.0-cmake release>
cd "$(dirname "$0")/.." && mkdir -p build
for d in "$1"/libs/*/include "$1"/libs/*/*/include; do [ -d "$d" ] && I="$I -isystem $d"; done
g++-14 -std=c++26 -O3 -Wall $I baseline-asio/bench.cpp -o build/asio-gcc -pthread &
clang++-19 -std=c++26 -O3 -Wall $I baseline-asio/bench.cpp -o build/asio-clang -pthread &
wait
