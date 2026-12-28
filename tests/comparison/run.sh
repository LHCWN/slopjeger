#!/bin/sh
set -eu
cd "$(dirname "$0")"
export LC_ALL=C
clang-tidy --version
cppcheck --version
clang-tidy local.cpp --config='{}' --checks='-*,bugprone-branch-clone,bugprone-chained-comparison' -- -std=c++17
cppcheck --quiet --enable=warning,style,performance --template='{file}:{line}: {id} {message}' --std=c++17 local.cpp

# Isolate sloplint's project discovery and generated configuration.
if command -v sloplint >/dev/null 2>&1; then
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    mkdir "$work/project"
    cp local.cpp "$work/project"
    export XDG_CACHE_HOME="$work/cache"
    cd "$work/project"
    sloplint --version
    sloplint init
    sloplint check --strictness standard
    sloplint check --strictness strict
else
    echo 'sloplint unavailable, skipping both profiles' >&2
fi
