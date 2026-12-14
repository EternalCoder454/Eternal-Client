//! The log's search: which rows match, and which match is the current one.
//! Matches are kept as line numbers, so they hold while rows come and go.

use crate::log_line::{self, LogBuffer};
use crate::log_rows::Rows;

#[derive(Default)]
pub struct Search {
    /// Whether the search bar shows.
    pub open: bool,
    pub query: String,
    /// The line numbers of the matching rows, in order.
    matches: Vec<u64>,
    /// Which of them is selected.
    current: Option<usize>,
}

impl Search {
    pub fn matches(&self) -> &[u64] {
        &self.matches
    }

    pub fn current_seq(&self) -> Option<u64> {
        self.current.and_then(|i| self.matches.get(i)).copied()
    }

    /// "3 of 17", "No matches", or nothing for an empty query.
    pub fn summary(&self) -> Option<String> {
        if self.query.is_empty() {
            return None;
        }
        Some(match self.current {
            Some(i) => format!("{} of {}", i + 1, self.matches.len()),
            None => "No matches".to_string(),
        })
    }

    /// Finds the matches among `rows` afresh. The current match stays where
    /// it was when it still matches; otherwise it is the first at or after
    /// line `near`.
    pub fn refresh(&mut self, rows: &Rows, buffer: &LogBuffer, near: u64) {
        let previous = self.current_seq();
        self.matches.clear();
        if !self.query.is_empty() {
            self.matches.extend(
                rows.iter()
                    .filter(|r| {
                        buffer
                            .get(r.seq)
                            .is_some_and(|l| log_line::contains(l.body(), &self.query))
                    })
                    .map(|r| r.seq),
            );
        }
        let want = previous.unwrap_or(near);
        let i = self.matches.partition_point(|&s| s < want);
        self.current = match self.matches.len() {
            0 => None,
            n => Some(i.min(n - 1)),
        };
    }

    /// Looks at one more row: it may match.
    pub fn add(&mut self, seq: u64, buffer: &LogBuffer) {
        if self.query.is_empty() || self.matches.last().is_some_and(|&m| m >= seq) {
            return;
        }
        if buffer
            .get(seq)
            .is_some_and(|l| log_line::contains(l.body(), &self.query))
        {
            self.matches.push(seq);
            if self.current.is_none() {
                self.current = Some(0);
            }
        }
    }

    /// Drops matches before line `first`.
    pub fn trim(&mut self, first: u64) {
        let gone = self.matches.partition_point(|&s| s < first);
        if gone > 0 {
            self.matches.drain(..gone);
            self.current = match (self.current, self.matches.len()) {
                (_, 0) => None,
                (Some(i), _) => Some(i.saturating_sub(gone)),
                (None, _) => None,
            };
        }
    }

    /// Steps to the next (or previous) match, wrapping round; returns its
    /// line number.
    pub fn step(&mut self, forward: bool) -> Option<u64> {
        let n = self.matches.len();
        if n == 0 {
            return None;
        }
        let i = match (self.current, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        self.current = Some(i);
        Some(self.matches[i])
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.matches.clear();
        self.current = None;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::log_rows::LEVELS;

    fn setup() -> (Rows, LogBuffer) {
        let mut buffer = LogBuffer::new(100);
        for i in 0..10 {
            buffer.push_raw(&format!(
                "2026-12-13T06:29:0{i}Z  INFO a: line {i} {}",
                if i % 3 == 0 { "needle" } else { "hay" }
            ));
        }
        (Rows::build(&buffer, [true; LEVELS], HashMap::new()), buffer)
    }

    #[test]
    fn counts_and_steps_with_wrap() {
        let (rows, buffer) = setup();
        let mut s = Search {
            query: "NEEDLE".into(),
            ..Default::default()
        };
        s.refresh(&rows, &buffer, 0);
        assert_eq!(s.matches(), [0, 3, 6, 9]);
        assert_eq!(s.summary().as_deref(), Some("1 of 4"));
        assert_eq!(s.step(true), Some(3));
        assert_eq!(s.step(false), Some(0));
        assert_eq!(s.step(false), Some(9));
        assert_eq!(s.step(true), Some(0));
    }

    #[test]
    fn starts_near_the_given_line_and_reports_none() {
        let (rows, buffer) = setup();
        let mut s = Search {
            query: "needle".into(),
            ..Default::default()
        };
        s.refresh(&rows, &buffer, 4);
        assert_eq!(s.current_seq(), Some(6));
        s.query = "zzz".into();
        s.refresh(&rows, &buffer, 0);
        assert_eq!(s.summary().as_deref(), Some("No matches"));
        assert_eq!(s.step(true), None);
        s.close();
        assert_eq!(s.summary(), None);
    }

    #[test]
    fn follows_new_rows_and_trimming() {
        let (rows, mut buffer) = setup();
        let mut s = Search {
            query: "needle".into(),
            ..Default::default()
        };
        s.refresh(&rows, &buffer, 0);
        let seq = buffer.push_raw("2026-12-13T06:29:59Z  INFO a: another needle");
        s.add(seq, &buffer);
        assert_eq!(s.matches().len(), 5);
        s.step(true);
        s.trim(4);
        assert_eq!(s.matches(), [6, 9, 10]);
        assert_eq!(s.current_seq(), Some(6));
    }
}
