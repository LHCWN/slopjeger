// Container names and member spellings adapted from Pathologist, copyright (c)
// 2024 trace contributors. See LICENSE-Pathologist and THIRD_PARTY.md.

#[derive(Clone, Copy, Eq, PartialEq)]
enum Family {
    Vector,
    Deque,
    List,
    ForwardList,
    Ordered,
    Unordered,
}

#[derive(Clone, Copy)]
pub(crate) struct Container<'a> {
    pub name: &'a str,
    family: Family,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum IteratorPosition {
    Element,
    End,
    Unknown,
}

#[derive(Clone, Copy)]
pub(crate) enum IteratorEffect {
    Preserves,
    ErasesArgument,
    ClearsElements,
    InvalidatesAll,
    InvalidatesOnSingleInsert,
    InvalidatesEndOrAll,
    MayInvalidate,
}

impl<'a> Container<'a> {
    pub fn from_name(name: &'a str) -> Option<Self> {
        use Family::*;
        let family = match name {
            "vector" => Vector,
            "deque" => Deque,
            "list" => List,
            "forward_list" => ForwardList,
            "map" | "multimap" | "set" | "multiset" => Ordered,
            "unordered_map" | "unordered_multimap" | "unordered_set" | "unordered_multiset" => {
                Unordered
            }
            _ => return None,
        };
        Some(Self { name, family })
    }

    pub fn header(self) -> &'a str {
        match self.name {
            "multimap" => "map",
            "multiset" => "set",
            "unordered_multimap" => "unordered_map",
            "unordered_multiset" => "unordered_set",
            name => name,
        }
    }

    pub fn written_type_parameters(self) -> usize {
        if matches!(self.header(), "map" | "unordered_map") {
            2
        } else {
            1
        }
    }

    pub fn acquire(self, method: &str, arity: usize, nonempty: bool) -> Option<IteratorPosition> {
        match (method, arity) {
            ("begin" | "cbegin", 0) => Some(if nonempty {
                IteratorPosition::Element
            } else {
                IteratorPosition::Unknown
            }),
            ("end" | "cend", 0) => Some(IteratorPosition::End),
            ("find", 1) if matches!(self.family, Family::Ordered | Family::Unordered) => {
                Some(IteratorPosition::Unknown)
            }
            ("lower_bound" | "upper_bound", 1) if self.family == Family::Ordered => {
                Some(IteratorPosition::Unknown)
            }
            _ => None,
        }
    }

    pub fn iterator_effect(self, method: &str, arity: usize) -> Option<IteratorEffect> {
        use Family::*;
        use IteratorEffect::*;
        let effect = match (self.family, method, arity) {
            (_, "clear", 0) => ClearsElements,
            (Vector | Deque | List | Ordered | Unordered, "erase", 1) => ErasesArgument,
            (Deque, "push_back" | "push_front", 1)
            | (Deque, "emplace_back" | "emplace_front", 0..=1)
            | (Deque, "emplace", 1..=2)
            | (Vector | Deque, "assign", 1..=2) => InvalidatesAll,
            (Deque, "insert", 2) => InvalidatesOnSingleInsert,
            (Vector, "push_back", 1) | (Vector, "emplace_back", 0..=1) => InvalidatesEndOrAll,
            (List | ForwardList, "assign", 1..=2) => ClearsElements,
            (List, "push_back" | "push_front", 1)
            | (List, "emplace_back" | "emplace_front", 0..=1)
            | (ForwardList, "push_front", 1)
            | (ForwardList, "emplace_front", 0..=1)
            | (List, "insert", 2..=3)
            | (List, "emplace", 1..=2)
            | (ForwardList, "insert_after", 2..=3)
            | (ForwardList, "emplace_after", 1..=2)
            | (ForwardList, "erase_after", 1)
            | (Ordered, "insert", 1..=2)
            | (Ordered, "emplace", 1..=2)
            | (Ordered, "emplace_hint" | "try_emplace" | "insert_or_assign", 2..=3) => Preserves,
            (Vector, "reserve", 1)
            | (Vector | Deque, "shrink_to_fit", 0)
            | (Vector, "insert", 2..=3)
            | (Deque, "insert", 3)
            | (Vector, "emplace", 1..=2)
            | (Unordered, "insert" | "emplace", 1..=2)
            | (Unordered, "emplace_hint" | "try_emplace" | "insert_or_assign", 2..=3)
            | (Unordered, "reserve" | "rehash", 1) => MayInvalidate,
            (_, "begin" | "cbegin" | "end" | "cend" | "empty", 0) => Preserves,
            (Vector | Deque | List | Ordered | Unordered, "size", 0) => Preserves,
            (Vector | Deque | List, "front" | "back", 0)
            | (ForwardList, "front", 0)
            | (Vector | Deque, "at", 1) => Preserves,
            (Vector, "capacity", 0) => Preserves,
            _ => return None,
        };
        Some(effect)
    }

    pub fn takes_iterator_position(self, method: &str, arity: usize) -> bool {
        use Family::*;
        matches!(
            (self.family, method, arity),
            (Vector | Deque | List, "insert", 2..=3)
                | (Vector | Deque | List, "emplace", 1..=2)
                | (ForwardList, "insert_after", 2..=3)
                | (ForwardList, "emplace_after", 1..=2)
                | (ForwardList, "erase_after", 1)
                | (Ordered | Unordered, "insert", 2)
                | (Ordered | Unordered, "emplace_hint", 2..=3)
        )
    }
}
