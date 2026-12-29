#include <api.hpp>

// λ keeps byte offsets distinct from character columns.
std::optional<Value> load(Path const& path) {
    auto result = OPEN(path);
    if (!result)
        return std::nullopt;
    return *result;
}
