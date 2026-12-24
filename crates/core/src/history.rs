//! Fixed-capacity ring buffer of samples for sparklines. Allocates once in `new`.

/// Ring buffer of `f32` samples; overwrites the oldest value when full.
#[derive(Debug)]
pub struct History {
    buf: Box<[f32]>,
    /// Index where the next value is written.
    head: usize,
    len: usize,
}

impl History {
    /// Creates an empty buffer that holds up to `capacity` samples.
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0.0; capacity].into_boxed_slice(),
            head: 0,
            len: 0,
        }
    }

    /// Appends a sample, dropping the oldest one when full.
    pub fn push(&mut self, value: f32) {
        let capacity = self.buf.len();
        if capacity == 0 {
            return;
        }
        self.buf[self.head] = value;
        self.head = (self.head + 1) % capacity;
        self.len = (self.len + 1).min(capacity);
    }

    /// Iterates samples from oldest to newest.
    pub fn iter(&self) -> impl Iterator<Item = f32> + '_ {
        let capacity = self.buf.len();
        let start = if self.len < capacity { 0 } else { self.head };
        (0..self.len).map(move |i| self.buf[(start + i) % capacity])
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Most recent sample.
    pub fn latest(&self) -> Option<f32> {
        if self.len == 0 {
            return None;
        }
        let capacity = self.buf.len();
        Some(self.buf[(self.head + capacity - 1) % capacity])
    }

    /// Largest non-NaN sample currently held.
    pub fn max(&self) -> Option<f32> {
        self.iter().filter(|v| !v.is_nan()).reduce(f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_values_in_order_once_full() {
        let mut h = History::new(3);
        for v in [1.0, 2.0, 3.0, 4.0] {
            h.push(v);
        }

        assert_eq!(h.iter().collect::<Vec<_>>(), vec![2.0, 3.0, 4.0]);
        assert_eq!(h.len(), 3);
        assert_eq!(h.capacity(), 3);
        assert_eq!(h.latest(), Some(4.0));
        assert_eq!(h.max(), Some(4.0));
    }

    #[test]
    fn partially_filled_buffer_iterates_from_the_start() {
        let mut h = History::new(4);
        h.push(5.0);
        h.push(1.0);

        assert_eq!(h.iter().collect::<Vec<_>>(), vec![5.0, 1.0]);
        assert_eq!(h.len(), 2);
        assert_eq!(h.latest(), Some(1.0));
        assert_eq!(h.max(), Some(5.0));
    }

    #[test]
    fn empty_buffer_has_no_latest_or_max() {
        let h = History::new(2);

        assert!(h.is_empty());
        assert_eq!(h.iter().count(), 0);
        assert_eq!(h.latest(), None);
        assert_eq!(h.max(), None);
    }

    #[test]
    fn max_ignores_nan() {
        let mut h = History::new(3);
        h.push(f32::NAN);
        h.push(2.0);
        h.push(1.0);

        assert_eq!(h.max(), Some(2.0));
    }

    #[test]
    fn zero_capacity_ignores_pushes() {
        let mut h = History::new(0);
        h.push(1.0);

        assert!(h.is_empty());
        assert_eq!(h.latest(), None);
    }

    #[test]
    fn wraps_many_times_without_growing() {
        let mut h = History::new(2);
        for i in 0..11 {
            h.push(i as f32);
        }

        assert_eq!(h.iter().collect::<Vec<_>>(), vec![9.0, 10.0]);
        assert_eq!(h.capacity(), 2);
    }
}
