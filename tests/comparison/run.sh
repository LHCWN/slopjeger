#!/bin/sh
set -eu
cd "$(dirname "$0")"
export LC_ALL=C
clang-tidy --version
cppcheck --version
clang-tidy local.cpp --config='{}' --checks='-*,bugprone-branch-clone,bugprone-chained-comparison' -- -std=c++17
cppcheck --quiet --enable=warning,style,performance --template='{file}:{line}: {id} {message}' --std=c++17 local.cpp
