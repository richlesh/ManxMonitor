//! A fixed-length series of recent values, oldest first.

use std::collections::VecDeque;

/// The last `capacity` values pushed. A new value pushes the oldest one out.
#[derive(Debug, Clone)]
pub struct History {
    capacity: usize,
    values: VecDeque<f32>,
}

impl History {
    /// An empty history holding at most `capacity` values (at least 2).
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(2);
        Self {
            capacity,
            values: VecDeque::with_capacity(capacity),
        }
    }

    /// How many values it holds when full.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Add the newest value. Anything that is not a finite number is stored
    /// as 0, so one bad reading can't break a chart.
    pub fn push(&mut self, value: f32) {
        if self.values.len() == self.capacity {
            self.values.pop_front();
        }
        self.values
            .push_back(if value.is_finite() { value } else { 0.0 });
    }

    /// The values, oldest first.
    pub fn to_vec(&self) -> Vec<f32> {
        self.values.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The newest value.
    pub fn last(&self) -> Option<f32> {
        self.values.back().copied()
    }

    /// Change the capacity, keeping the newest values that still fit.
    pub fn resize(&mut self, capacity: usize) {
        self.capacity = capacity.max(2);
        while self.values.len() > self.capacity {
            self.values.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_only_the_newest_values_in_order() {
        let mut h = History::new(3);
        assert!(h.is_empty());
        for v in 1..=5 {
            h.push(v as f32);
        }
        assert_eq!(h.to_vec(), [3.0, 4.0, 5.0]);
        assert_eq!(h.last(), Some(5.0));
        assert_eq!(h.len(), 3);
    }

    #[test]
    fn a_bad_reading_is_stored_as_zero() {
        let mut h = History::new(4);
        h.push(f32::NAN);
        h.push(f32::INFINITY);
        h.push(2.5);
        assert_eq!(h.to_vec(), [0.0, 0.0, 2.5]);
    }

    #[test]
    fn resizing_drops_the_oldest_values() {
        let mut h = History::new(5);
        for v in 0..5 {
            h.push(v as f32);
        }
        h.resize(2);
        assert_eq!(h.to_vec(), [3.0, 4.0]);
        assert_eq!(h.capacity(), 2);
        h.resize(0);
        assert_eq!(h.capacity(), 2, "never fewer than two points");
    }
}
