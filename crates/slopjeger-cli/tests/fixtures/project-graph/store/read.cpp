#include "../api/store.hpp"
#include "../app/ops.hpp"
static int local() { return 2; }
namespace store {
int read() {
    ::local();
    return ::app::mirror();
}
}
