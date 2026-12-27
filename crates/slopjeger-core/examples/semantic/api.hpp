struct Path {};
struct Result {};
namespace io {
    int open(const char*);
    Result open(Path const&, int = 0);
}
namespace other {
    int open(Path const&);
}
#define OPEN(x) io::open(x)
