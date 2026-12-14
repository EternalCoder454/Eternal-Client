//! Eternal: what the book screens add over vanilla, all on the client: an
//! undo history for the book and quill, and a search over a written book.
//! Nothing here changes what is sent to the server.

use std::time::{Duration, Instant};

/// The most undo steps kept.
const HISTORY_LIMIT: usize = 200;
/// Typed characters this close together undo as one step.
const COALESCE: Duration = Duration::from_millis(900);

/// The whole book as it was, with the page and the caret.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub pages: Vec<String>,
    pub page: usize,
    pub cursor: usize,
}

/// Undo and redo for the book and quill.
#[derive(Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_typed: Option<Instant>,
}

impl History {
    /// Remembers the book as it was before a change. A run of typed
    /// characters is one step.
    pub fn record(&mut self, before: Snapshot, typed: bool) {
        let now = Instant::now();
        let continues = typed && self.last_typed.is_some_and(|t| now - t < COALESCE);
        self.last_typed = typed.then_some(now);
        self.redo.clear();
        if continues {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
    }

    /// The book to go back to, given the one shown now.
    pub fn undo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let back = self.undo.pop()?;
        self.redo.push(current);
        self.last_typed = None;
        Some(back)
    }

    /// The book to go forward to, given the one shown now.
    pub fn redo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let forward = self.redo.pop()?;
        self.undo.push(current);
        self.last_typed = None;
        Some(forward)
    }
}

/// What a search over the pages found.
#[derive(Debug, PartialEq)]
pub enum Found {
    /// A page number typed on its own: jump there.
    Page(usize),
    /// The first page after `from` (wrapping) holding the text, and how many
    /// pages hold it.
    Text {
        page: usize,
        pages_with: usize,
    },
    None,
}

/// Looks `query` up in the pages: a number is a page, anything else is text
/// matched without regard to case, starting after page `from`.
pub fn search(pages: &[String], query: &str, from: usize) -> Found {
    let query = query.trim();
    if query.is_empty() {
        return Found::None;
    }
    if let Ok(number) = query.parse::<usize>() {
        return if (1..=pages.len()).contains(&number) {
            Found::Page(number - 1)
        } else {
            Found::None
        };
    }
    let needle = query.to_lowercase();
    let holds: Vec<bool> = pages
        .iter()
        .map(|page| page.to_lowercase().contains(&needle))
        .collect();
    let pages_with = holds.iter().filter(|&&h| h).count();
    (1..=pages.len())
        .map(|step| (from + step) % pages.len())
        .find(|&page| holds[page])
        .map_or(Found::None, |page| Found::Text { page, pages_with })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(text: &str) -> Snapshot {
        Snapshot {
            pages: vec![text.to_owned()],
            page: 0,
            cursor: text.len(),
        }
    }

    #[test]
    fn undo_and_redo_walk_the_history() {
        let mut history = History::default();
        history.record(snap(""), false);
        history.record(snap("a"), false);
        let back = history.undo(snap("ab")).expect("undo");
        assert_eq!(back, snap("a"));
        let back = history.undo(snap("a")).expect("undo");
        assert_eq!(back, snap(""));
        assert!(history.undo(snap("")).is_none());
        assert_eq!(history.redo(snap("")), Some(snap("a")));
        history.record(snap("a"), false);
        assert!(history.redo(snap("x")).is_none());
    }

    #[test]
    fn typed_runs_are_one_step() {
        let mut history = History::default();
        history.record(snap(""), true);
        history.record(snap("a"), true);
        history.record(snap("ab"), true);
        assert_eq!(history.undo(snap("abc")), Some(snap("")));
        assert!(history.undo(snap("")).is_none());
    }

    #[test]
    fn search_finds_text_pages_and_numbers() {
        let pages: Vec<String> = ["alpha", "Beta gamma", "gamma again"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            search(&pages, "GAMMA", 0),
            Found::Text {
                page: 1,
                pages_with: 2
            }
        );
        assert_eq!(
            search(&pages, "gamma", 1),
            Found::Text {
                page: 2,
                pages_with: 2
            }
        );
        assert_eq!(
            search(&pages, "gamma", 2),
            Found::Text {
                page: 1,
                pages_with: 2
            }
        );
        assert_eq!(
            search(&pages, "alpha", 0),
            Found::Text {
                page: 0,
                pages_with: 1
            }
        );
        assert_eq!(search(&pages, "3", 0), Found::Page(2));
        assert_eq!(search(&pages, "9", 0), Found::None);
        assert_eq!(search(&pages, "zeta", 0), Found::None);
    }
}
