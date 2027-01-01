#include <deque>
#include <forward_list>
#include <list>
#include <map>
#include <unordered_map>
#include <vector>
#include "unavailable_sdk.h"

int deque_append(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(1);
    return *it;
}

int deque_emplace(std::deque<int>& values) {
    auto it = values.begin();
    values.emplace(it, 2);
    return *it;
}

bool deque_insert(std::deque<int>& values) {
    auto it = values.end();
    values.insert(it, 1);
    return it == values.end();
}

bool deque_empty_insert(std::deque<int>& values) {
    auto it = values.end();
    values.insert(it, {});
    return it == values.end();
}

bool vector_end(std::vector<int>& values) {
    auto it = values.cend();
    values.push_back(2);
    return it == values.cend();
}

int erased_element(std::map<int, int>& values) {
    auto it = values.find(1);
    if (it == values.end()) return 0;
    values.erase(it);
    return it->second;
}

int cleared_list() {
    std::list<int> values{1, 2};
    auto it = values.begin();
    values.clear();
    return *it;
}

int cleared_forward_list() {
    std::forward_list<int> values{1};
    auto it = values.cbegin();
    values.push_front(2);
    values.insert_after(it, 3);
    values.erase_after(it);
    values.clear();
    return *it;
}

void ordered_insert_then_erase(std::map<int, int>& values) {
    auto it = values.lower_bound(1);
    if (it == values.end()) return;
    values.insert_or_assign(2, 3);
    values.erase(it);
    ++it;
}

bool unordered_erase(std::unordered_map<int, int>& values) {
    auto it = values.find(3);
    if (it == values.end()) return false;
    values.erase(it);
    if (it != values.end()) return true;
    return false;
}

int stable_list(std::list<int>& values) {
    auto it = values.begin();
    values.push_front(3);
    return *it;
}

int stable_deque_reference(std::deque<int>& values) {
    auto& value = values.front();
    values.push_front(11);
    return value;
}

int stable_ordered_map(std::map<int, int>& values) {
    auto it = values.begin();
    values.emplace(4, 5);
    return it->second;
}

int may_reallocate(std::vector<int>& values) {
    auto it = values.begin();
    values.push_back(6);
    return *it;
}

int may_rehash(std::unordered_map<int, int>& values) {
    auto it = values.begin();
    values.emplace(7, 8);
    return it->second;
}

bool erase_and_refresh(std::vector<int>& values) {
    auto it = values.begin();
    it = values.erase(it);
    return it == values.end();
}

int nested_return(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(13);
    return *it + 1;
}

bool nested_condition(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(14);
    if (*it == 0) return true;
    return false;
}

void nested_argument(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(15);
    values.push_back(*it);
}

bool nested_end(std::vector<int>& values) {
    auto it = values.cend();
    values.push_back(16);
    return !(it == values.cend());
}

int unevaluated_dereference(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(17);
    return sizeof(*it) + noexcept(*it);
}

bool inactive_operand(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(18);
    return false && *it == 0;
}

int deferred_dereference(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(19);
    auto deferred = [&] { return *it; };
    return 0;
}

int refreshed_in_expression(std::deque<int>& values) {
    auto it = values.begin();
    values.push_back(20);
    return (it = values.begin(), *it + 1);
}

struct Lookalike {
    int* begin();
    void push_back(int);
};

int custom_container(Lookalike& values) {
    auto it = values.begin();
    values.push_back(9);
    return *it;
}

void refresh(std::deque<int>& values);

int unknown_call(std::deque<int>& values) {
    auto it = values.begin();
    refresh(values);
    values.push_back(10);
    return *it;
}

#define ADD_VALUE(values) values.push_back(12)

int macro_mutation(std::deque<int>& values) {
    auto it = values.begin();
    ADD_VALUE(values);
    return *it;
}
