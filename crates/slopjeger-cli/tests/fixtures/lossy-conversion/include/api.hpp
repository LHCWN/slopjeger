#pragma once

// Stand-ins for the standard declarations in this source-only fixture.
namespace std {
struct nullopt_t {};
inline constexpr nullopt_t nullopt{};
template<class T, class E> class expected {
public:
    explicit operator bool() const;
    bool has_value() const;
    const T& operator*() const;
};
template<class T> class optional {
public:
    optional() = default;
    optional(nullopt_t);
    optional(const T&);
    explicit operator bool() const;
    bool has_value() const;
    const T& operator*() const;
};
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

#define OPEN(x) io::open(x)
