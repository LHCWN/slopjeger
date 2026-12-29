namespace std { template<class V, class E> struct expected {}; }
struct Error {};
std::expected<void, Error> first();
std::expected<void, Error> first();
std::expected<void, Error> first() { return {}; }
std::expected<void, Error> second() { return {}; }
std::expected<void, Error> third() { return {}; }
std::expected<void, Error> fourth() { return {}; }
std::expected<void, Error> fifth() { return {}; }
int legacy() { return 0; }
int outlier() { return 0; }
int unknown1() { return 1; }
int unknown2() { return 1; }
int unknown3() { return 1; }
using Status = int;
Status unknown4() { return 1; }
