#include "../api/store.hpp"
#include "ops.hpp"

static int local() { return 1; }
namespace app { int mirror() { return 0; } }

int entry(store::Token) {
    auto reference = &::store::read;
    ::local();
    return ::store::read();
}

int unknown(int arg) { return ::store::ambiguous(arg); }
int separate() { return ::store::detached(); }
