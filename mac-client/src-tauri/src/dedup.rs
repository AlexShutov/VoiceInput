use std::collections::{HashSet, VecDeque};

/// Дедупликация prompt_id в памяти (без диска, D20): последние N обработанных текстов.
#[derive(Debug, Clone)]
pub struct PromptDedup {
    capacity: usize,
    order: VecDeque<String>,
    seen: HashSet<String>,
}

impl PromptDedup {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            order: VecDeque::with_capacity(capacity),
            seen: HashSet::with_capacity(capacity),
        }
    }

    /// Возвращает true, если prompt_id уже встречался, иначе запоминает его.
    pub fn seen_before(&mut self, prompt_id: &str) -> bool {
        if self.seen.contains(prompt_id) {
            return true;
        }
        if self.order.len() == self.capacity {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        let owned = prompt_id.to_string();
        self.seen.insert(owned.clone());
        self.order.push_back(owned);
        false
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.seen.clear();
    }
}

impl Default for PromptDedup {
    fn default() -> Self {
        Self::new(16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_duplicates_within_window() {
        let mut dedup = PromptDedup::new(4);
        assert!(!dedup.seen_before("p1"));
        assert!(dedup.seen_before("p1"));
        assert!(!dedup.seen_before("p2"));
        assert!(!dedup.seen_before("p3"));
        assert!(!dedup.seen_before("p4"));
        assert_eq!(dedup.len(), 4);
        assert!(dedup.seen_before("p2"));
    }

    #[test]
    fn evicts_oldest_prompt_id() {
        let mut dedup = PromptDedup::new(3);
        for id in ["a", "b", "c"] {
            assert!(!dedup.seen_before(id));
        }
        assert!(!dedup.seen_before("d"));
        // "a" вытеснен — теперь считается новым
        assert!(!dedup.seen_before("a"));
        assert!(dedup.seen_before("d"));
    }

    #[test]
    fn capacity_minimum_one() {
        let mut dedup = PromptDedup::new(0);
        assert!(!dedup.seen_before("x"));
        assert!(dedup.seen_before("x"));
        assert!(!dedup.seen_before("y"));
        assert!(!dedup.seen_before("x"));
    }
}
