#include "call.hpp"
int alpha(int first, int second) {
    int sum = ::transform(first);
    sum = sum + second;
    return sum * 2;
}
int changed_callee(int first, int second) {
    int sum = ::alternate(first);
    sum = sum + second;
    return sum * 2;
}
int changed_literal(int first, int second) {
    int sum = ::transform(first);
    sum = sum + second;
    return sum * 3;
}
int changed_binding(int first, int second) {
    int sum = ::transform(second);
    sum = sum + first;
    return sum * 2;
}
