#ifndef SLOPJEGER_TEST_API_HPP
#define SLOPJEGER_TEST_API_HPP
struct Path {};
struct Result {};
struct Optional {};
namespace io {
    int open(const char*);
#if FEATURE
    Result open(Path const&, int = 0);
#else
    Optional open(Path const&, int = 0);
#endif
}
#define OPEN(x) \
    io::open(x)
#endif
