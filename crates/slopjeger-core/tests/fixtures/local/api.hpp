#pragma once

// Minimal declarations for the source-only rule matrix.
namespace std {
template<class E> struct unexpected {
    explicit unexpected(E);
};
template<class T, class E> struct expected {
    expected() = default;
    explicit operator bool() const;
    bool has_value() const;
    template<class U> expected(unexpected<U>);
};
template<class T> struct optional {
    explicit operator bool() const;
    bool has_value() const;
};
struct nullopt_t {};
inline constexpr nullopt_t nullopt{};
}

struct Path {};
struct Value {};
struct Error {};
struct DomainError {};
struct NetworkError {};

namespace io {
std::expected<Value, Error> open(Path const&, int = 0);
int open(char const*);
std::optional<Value> find(Path const&);
int status(Path const&);
bool ready(Path const&);
int plain(Path const&);
[[nodiscard]] int number(Path const&);
int annotated(Path const&);
[[nodiscard("read this")]] int annotated(Path const&);
void log();
void recover();
}

#define OPEN(x) io::open(x)
