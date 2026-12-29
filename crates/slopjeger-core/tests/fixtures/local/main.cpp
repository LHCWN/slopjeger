#include "api.hpp"

void work();

void branched(bool b) {
    if (b) work(); else work();
}

void empty_handler() {
    try { work(); } catch (...) {}
}

bool chained(int a, int b, int c) {
    return a < b < c;
}

void trailing_return() {
    work();
    return;
}

// λ marks a conversion whose return is spelled in this file.
std::optional<Value> drop(Path const& path) {
    auto result = OPEN(path);
    if (!result) return std::nullopt;
    return {};
}

int run(Path const& path) {
    try {
        work();
    } catch (...) {
        ::io::log();
        return 0;
    }
    return 0;
}

std::expected<Value, Error> mixed(Path const& path, bool b) {
    if (b) throw DomainError{};
    return std::unexpected(Error{});
}

void discard(Path const& path) {
    io::number(path);
}

bool pending() {
    // TODO: implement
    return true;
}
