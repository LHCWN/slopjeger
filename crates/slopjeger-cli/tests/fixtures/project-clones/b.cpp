#include "call.hpp"
int beta(int x, int y) {
    int value=::transform(x);
    value=value+y; // This comment is immaterial.
    return value*2;
}
int gamma(int lhs, int rhs) {
    int result = ::transform(lhs);
    result = result + rhs;
    return result * 2;
}
int shadowed(int first, int second) {
    int sum = ::transform(first);
    { int second = 1; sum = sum + second; }
    return sum * 2;
}
