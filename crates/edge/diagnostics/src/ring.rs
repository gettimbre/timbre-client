//! Last log lines kept in memory for diagnostics and crash files.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError, TryLockError};

/// Bounded buffer of already redacted log lines.
#[derive(Debug)]
pub struct LogRing {
    lines: Mutex<VecDeque<String>>,
    capacity: usize,
}

impl LogRing {
    /// Buffer holding at most `capacity` lines.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: Mutex::new(VecDeque::with_capacity(capacity)),
            capacity: capacity.max(1),
        }
    }

    /// Append one line, dropping the oldest when full.
    pub fn push(&self, line: &str) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        while lines.len() >= self.capacity {
            lines.pop_front();
        }
        lines.push_back(line.trim_end().to_owned());
    }

    /// The newest `count` lines, oldest first.
    #[must_use]
    pub fn tail(&self, count: usize) -> Vec<String> {
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines
            .iter()
            .skip(lines.len().saturating_sub(count))
            .cloned()
            .collect()
    }

    /// [`Self::tail`] for the panic hook: empty when the panicking thread may
    /// itself hold the lock.
    #[must_use]
    pub fn try_tail(&self, count: usize) -> Vec<String> {
        let lines = match self.lines.try_lock() {
            Ok(lines) => lines,
            Err(TryLockError::Poisoned(err)) => err.into_inner(),
            Err(TryLockError::WouldBlock) => return Vec::new(),
        };
        lines
            .iter()
            .skip(lines.len().saturating_sub(count))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::LogRing;

    #[test]
    fn keeps_only_the_newest_lines() {
        let ring = LogRing::new(3);
        for n in 0..5 {
            ring.push(&format!("line {n}\n"));
        }
        assert_eq!(ring.tail(10), ["line 2", "line 3", "line 4"]);
        assert_eq!(ring.try_tail(1), ["line 4"]);
    }
}
