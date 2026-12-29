#pragma once

// Stand-ins for the library headers in the test snapshot.
namespace std {
template<class T, class E> class expected {};
template<class T> class optional {};
}

struct Path {};
struct Value {};
struct Error {};

namespace io {
    int open(char const*);
#if FEATURE
    std::expected<Value, Error> open(Path const&, int = 0);
#else
    std::optional<Value> open(Path const&, int = 0);
#endif
}

namespace other {
    int open(char const*);
}
