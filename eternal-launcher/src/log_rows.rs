//! What the log list shows, row by row. Lines are folded as they arrive:
//!
//! - identical lines in a row become one row with a count ("x7");
//! - a line without a level that carries on the one before it (an indented
//!   stack trace, a "Caused by", a panic's note) becomes a child row under it,
//!   and a group of more than [`COLLAPSE_OVER`] children folds shut once the
//!   next line arrives (unless the user opened it);
//! - lines whose level is switched off are left out, groups whole.
//!
//! Every change comes back as an [`Edit`] to apply to the list, so a line
//! arriving costs a few comparisons and no row is rebuilt.

use std::collections::{HashMap, VecDeque};

use crate::log_line::{Level, LogBuffer, LogLine, Source};

/// A group with more children than this folds shut when it ends.
pub const COLLAPSE_OVER: u32 = 3;

/// The level toggles; Debug covers Trace too.
pub const LEVELS: usize = 4;

pub fn level_index(level: Level) -> usize {
    match level {
        Level::Error => 0,
        Level::Warn => 1,
        Level::Info => 2,
        Level::Debug | Level::Trace => 3,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The line's sequence number (the first of a run of identical lines).
    pub seq: u64,
    /// The last of a run of identical lines; `seq` for any other row. The
    /// children of a parent follow this line.
    pub latest: u64,
    /// How many identical lines this row stands for.
    pub count: u32,
    /// A continuation line shown under its parent.
    pub child: bool,
    /// How many continuation lines follow a parent.
    pub children: u32,
    /// Whether they are hidden.
    pub folded: bool,
}

impl Row {
    fn new(seq: u64) -> Self {
        Self {
            seq,
            latest: seq,
            count: 1,
            child: false,
            children: 0,
            folded: false,
        }
    }

    /// Whether the row has a group that can be opened and closed.
    pub fn is_group(&self) -> bool {
        !self.child && self.children > 0
    }
}

/// A change to the list: `remove` rows at `at` become `insert` rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub at: usize,
    pub remove: usize,
    pub insert: usize,
}

pub struct Rows {
    rows: VecDeque<Row>,
    levels: [bool; LEVELS],
    /// The index of the last row that isn't a child.
    last_top: Option<usize>,
    /// Whether the line after can be a child: the last game line's group,
    /// and whether that group is shown.
    group: Option<bool>,
    /// Groups the user opened (true) or closed (false), by parent line.
    overrides: HashMap<u64, bool>,
}

impl Rows {
    pub fn new(levels: [bool; LEVELS], overrides: HashMap<u64, bool>) -> Self {
        Self {
            rows: VecDeque::new(),
            levels,
            last_top: None,
            group: None,
            overrides,
        }
    }

    /// Rows for every line of `buffer`.
    pub fn build(
        buffer: &LogBuffer,
        levels: [bool; LEVELS],
        overrides: HashMap<u64, bool>,
    ) -> Self {
        let mut rows = Self::new(levels, overrides);
        for (seq, line) in buffer.iter() {
            rows.push(seq, line, buffer);
        }
        rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn get(&self, ix: usize) -> Option<&Row> {
        self.rows.get(ix)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter()
    }

    pub fn overrides(&self) -> &HashMap<u64, bool> {
        &self.overrides
    }

    /// The index of the row for line `seq`, or the first row after it.
    pub fn index_of(&self, seq: u64) -> usize {
        self.rows.partition_point(|r| r.seq < seq)
    }

    /// Whether `line` carries on the line before it.
    fn continues(line: &LogLine) -> bool {
        if line.source != Source::Game || line.level.is_some() {
            return false;
        }
        let t = line.text.as_str();
        t.starts_with(char::is_whitespace)
            || [
                "Caused by",
                "at ",
                "note:",
                "stack backtrace",
                "Stack backtrace",
            ]
            .iter()
            .any(|p| t.starts_with(p))
    }

    fn passes(&self, line: &LogLine) -> bool {
        line.source == Source::Launcher || self.levels[level_index(line.effective)]
    }

    /// Takes in line `seq` (the newest in `buffer`, or while rebuilding the
    /// one being walked to), and says what changed.
    pub fn push(&mut self, seq: u64, line: &LogLine, buffer: &LogBuffer) -> Vec<Edit> {
        let mut edits = Vec::new();
        if Self::continues(line)
            && let Some(shown) = self.group
        {
            if shown {
                self.add_child(seq, &mut edits);
            }
            return edits;
        }
        // A new top-level line ends the group before it.
        let shown = self.passes(line);
        if let Some(edit) = self.close() {
            edits.push(edit);
        }
        self.group = (line.source == Source::Game).then_some(shown);
        if !shown {
            return edits;
        }
        if let Some(i) = self.last_top
            && let Some(last) = self.rows.get(i)
            && last.children == 0
            && last.count < u32::MAX
            && i + 1 == self.rows.len()
            && Self::repeats(line, buffer.get(last.latest))
        {
            let row = &mut self.rows[i];
            row.count += 1;
            row.latest = seq;
            edits.push(Edit {
                at: i,
                remove: 1,
                insert: 1,
            });
            return edits;
        }
        let mut row = Row::new(seq);
        row.folded = self.overrides.get(&seq) == Some(&false);
        self.last_top = Some(self.rows.len());
        edits.push(Edit {
            at: self.rows.len(),
            remove: 0,
            insert: 1,
        });
        self.rows.push_back(row);
        edits
    }

    /// Whether `line` says the same as `last`: same level, same text after
    /// the timestamp. Lines of the launcher and without a level don't fold.
    fn repeats(line: &LogLine, last: Option<&LogLine>) -> bool {
        let Some(last) = last else { return false };
        line.source == Source::Game
            && last.source == Source::Game
            && line.level.is_some()
            && line.level == last.level
            && line.body() == last.body()
    }

    fn add_child(&mut self, seq: u64, edits: &mut Vec<Edit>) {
        let Some(top) = self.last_top else { return };
        // A child belongs to the newest of a run of repeats: split it off.
        let parent = &mut self.rows[top];
        if parent.count > 1 {
            parent.count -= 1;
            edits.push(Edit {
                at: top,
                remove: 1,
                insert: 1,
            });
            let mut row = Row::new(parent.latest);
            row.folded = self.overrides.get(&row.seq) == Some(&false);
            self.rows.push_back(row);
            edits.push(Edit {
                at: top + 1,
                remove: 0,
                insert: 1,
            });
            self.last_top = Some(top + 1);
        }
        let top = self.last_top.unwrap_or(top);
        let parent = &mut self.rows[top];
        parent.children += 1;
        if parent.folded {
            edits.push(Edit {
                at: top,
                remove: 1,
                insert: 1,
            });
        } else {
            let mut row = Row::new(seq);
            row.child = true;
            let at = self.rows.len();
            self.rows.push_back(row);
            edits.push(Edit {
                at,
                remove: 0,
                insert: 1,
            });
        }
    }

    /// Ends the open group: a long one folds, unless the user opened it.
    fn close(&mut self) -> Option<Edit> {
        let top = self.last_top?;
        let row = self.rows.get(top)?;
        if row.children <= COLLAPSE_OVER
            || row.folded
            || self.overrides.get(&row.latest) == Some(&true)
        {
            return None;
        }
        let shown = self.rows.len() - top;
        self.rows.truncate(top + 1);
        self.rows[top].folded = true;
        Some(Edit {
            at: top,
            remove: shown,
            insert: 1,
        })
    }

    /// The user opens or closes the group at `ix`.
    pub fn toggle(&mut self, ix: usize) -> Option<Edit> {
        let row = self.rows.get(ix)?;
        if !row.is_group() {
            return None;
        }
        let (latest, children) = (row.latest, row.children as usize);
        if row.folded {
            self.overrides.insert(latest, true);
            self.rows[ix].folded = false;
            // Only the last group can have rows after it to move aside, and
            // then they follow it; any other has none.
            let after: Vec<Row> = self.rows.drain(ix + 1..).collect();
            for k in 1..=children as u64 {
                let mut child = Row::new(latest + k);
                child.child = true;
                self.rows.push_back(child);
            }
            self.rows.extend(after);
            if let Some(top) = self.last_top.as_mut()
                && *top > ix
            {
                *top += children;
            }
            Some(Edit {
                at: ix,
                remove: 1,
                insert: 1 + children,
            })
        } else {
            self.overrides.insert(latest, false);
            self.rows[ix].folded = true;
            self.rows.drain(ix + 1..ix + 1 + children);
            if let Some(top) = self.last_top.as_mut()
                && *top > ix
            {
                *top -= children;
            }
            Some(Edit {
                at: ix,
                remove: 1 + children,
                insert: 1,
            })
        }
    }

    /// Drops the rows of lines before `first`; returns how many.
    pub fn trim(&mut self, first: u64) -> usize {
        let gone = self.rows.partition_point(|r| r.seq < first);
        if gone == 0 {
            return 0;
        }
        self.rows.drain(..gone);
        self.last_top = self.last_top.and_then(|t| t.checked_sub(gone));
        if self.last_top.is_none() {
            self.group = None;
        }
        if self.overrides.len() > 4096 {
            self.overrides.retain(|&k, _| k >= first);
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; LEVELS] = [true; LEVELS];

    fn line(n: u32, level: &str, msg: &str) -> String {
        format!("2026-12-13T06:29:{:02}Z {level} a::b: {msg}", n % 60)
    }

    /// Pushes `lines` as the view does, returning the rows, the buffer and the
    /// edits applied to a mirror of the list.
    fn feed(lines: &[String], levels: [bool; LEVELS]) -> (Rows, LogBuffer, usize) {
        let mut buffer = LogBuffer::new(10_000);
        let mut rows = Rows::new(levels, HashMap::new());
        let mut mirror = 0usize;
        for l in lines {
            let seq = buffer.push_raw(l);
            let line = buffer.get(seq).unwrap().clone();
            for e in rows.push(seq, &line, &buffer) {
                mirror = mirror - e.remove + e.insert;
            }
            assert_eq!(mirror, rows.len(), "edits track the row count");
        }
        (rows, buffer, mirror)
    }

    fn trace(n: usize) -> Vec<String> {
        let mut v = vec![line(0, "ERROR", "boom")];
        v.extend((0..n).map(|i| format!("    at frame {i}")));
        v
    }

    #[test]
    fn folds_identical_lines() {
        let lines = [
            line(1, " INFO", "tick"),
            line(2, " INFO", "tick"),
            line(3, " INFO", "tick"),
            line(4, " WARN", "tick"),
            line(5, " INFO", "tick"),
        ];
        let (rows, ..) = feed(&lines, ALL);
        let counts: Vec<u32> = rows.iter().map(|r| r.count).collect();
        assert_eq!(counts, [3, 1, 1]);
        assert_eq!(rows.get(0).unwrap().latest, 2);
    }

    #[test]
    fn groups_a_stack_trace_and_keeps_a_short_one_open() {
        let (rows, ..) = feed(&trace(3), ALL);
        assert_eq!(rows.len(), 4);
        assert!(rows.get(1).unwrap().child);
        assert!(rows.get(0).unwrap().is_group());
        assert!(!rows.get(0).unwrap().folded);
    }

    #[test]
    fn a_long_group_folds_when_the_next_line_comes() {
        let mut lines = trace(10);
        let (rows, ..) = feed(&lines, ALL);
        // Still the newest: shown in full.
        assert_eq!(rows.len(), 11);

        lines.push(line(9, " INFO", "later"));
        let (rows, _, mirror) = feed(&lines, ALL);
        assert_eq!(mirror, 2);
        let parent = rows.get(0).unwrap();
        assert!(parent.folded);
        assert_eq!(parent.children, 10);
    }

    #[test]
    fn toggling_opens_and_closes_a_group_and_is_remembered() {
        let mut lines = trace(6);
        lines.push(line(9, " INFO", "later"));
        let mut buffer = LogBuffer::new(100);
        let mut rows = Rows::new(ALL, HashMap::new());
        for l in &lines {
            let seq = buffer.push_raw(l);
            let line = buffer.get(seq).unwrap().clone();
            rows.push(seq, &line, &buffer);
        }
        assert_eq!(rows.len(), 2);
        let edit = rows.toggle(0).unwrap();
        assert_eq!(
            edit,
            Edit {
                at: 0,
                remove: 1,
                insert: 7
            }
        );
        assert_eq!(rows.len(), 8);
        assert_eq!(rows.get(7).unwrap().seq, 7);
        assert_eq!(rows.get(1).unwrap().seq, 1);
        // Rebuilding keeps the choice.
        let rebuilt = Rows::build(&buffer, ALL, rows.overrides().clone());
        assert_eq!(rebuilt.len(), 8);
        let edit = rows.toggle(0).unwrap();
        assert_eq!(edit.remove, 7);
        assert_eq!(rows.len(), 2);
        assert!(rows.toggle(1).is_none());
    }

    #[test]
    fn a_child_after_repeats_splits_off_the_newest() {
        let lines = [
            line(1, "ERROR", "again"),
            line(2, "ERROR", "again"),
            "    at somewhere".to_string(),
        ];
        let (rows, ..) = feed(&lines, ALL);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.get(0).unwrap().count, 1);
        let parent = rows.get(1).unwrap();
        assert_eq!((parent.seq, parent.children), (1, 1));
        assert!(rows.get(2).unwrap().child);
    }

    #[test]
    fn hidden_levels_take_their_groups_with_them() {
        let mut lines = trace(2);
        lines.push(line(3, " INFO", "kept"));
        lines.push("    indented under the info".to_string());
        let (rows, buffer, _) = feed(&lines, [false, true, true, true]);
        let seqs: Vec<u64> = rows.iter().map(|r| r.seq).collect();
        assert_eq!(seqs, [3, 4]);
        assert!(buffer.get(4).unwrap().level.is_none());
    }

    #[test]
    fn plain_lines_without_a_group_stay_top_level() {
        let lines = [
            "plain one".to_string(),
            "plain two".to_string(),
            line(1, " INFO", "x"),
        ];
        let (rows, ..) = feed(&lines, ALL);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| !r.child));
    }

    #[test]
    fn incremental_and_rebuilt_rows_agree() {
        let mut lines = Vec::new();
        for i in 0..40u32 {
            lines.push(line(i, if i % 7 == 0 { " WARN" } else { " INFO" }, "same"));
            if i % 5 == 0 {
                lines.extend(trace(1 + (i as usize % 6)));
            }
            lines.push(line(i, " INFO", &format!("n{}", i / 3)));
        }
        let (live, buffer, _) = feed(&lines, ALL);
        let rebuilt = Rows::build(&buffer, ALL, HashMap::new());
        assert_eq!(
            live.iter().collect::<Vec<_>>(),
            rebuilt.iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn trimming_drops_old_rows() {
        let lines: Vec<String> = (0..10)
            .map(|i| line(i, " INFO", &format!("m{i}")))
            .collect();
        let (mut rows, ..) = feed(&lines, ALL);
        assert_eq!(rows.trim(4), 4);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows.get(0).unwrap().seq, 4);
        assert_eq!(rows.index_of(7), 3);
    }
}
