#pragma once
#include "api.hpp"
// Keep both ends of the invocation after a multibyte character: λ.
inline void load(Path const& path) { OPEN(path); }
