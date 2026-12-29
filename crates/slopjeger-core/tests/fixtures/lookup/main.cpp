#include "api.hpp"
#define OPEN(x) io::open(x)

// Original byte offsets after a multibyte character: λ.
void read_path(Path const& path) { OPEN(path); }
void read_status(const char* name) { ::io::open(name); }
void read_other(const char* name) { other::open(name); }
