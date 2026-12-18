//! Eternal: books as text files. Export writes a book's pages to a `.txt` in
//! `<game dir>/books/`, with or without the `§` formatting codes; import
//! reads one back and cuts it into pages that fit a book and quill.

use std::path::{Path, PathBuf};

use crate::ui::book_format;
use crate::ui::text_edit::{split_lines, utf16_len};

/// The line that starts each page in an exported file.
const MARKER_PREFIX: &str = "=== Page ";
const MARKER_SUFFIX: &str = " ===";

/// `<game dir>/books`.
pub fn books_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("books")
}

/// The file's text for `pages`: a line `=== Page n ===` before each, so an
/// export reads on its own and imports back as the same pages.
pub fn export_text(pages: &[String], keep_formatting: bool) -> String {
    let mut out = String::new();
    for (i, page) in pages.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{MARKER_PREFIX}{}{MARKER_SUFFIX}\n", i + 1));
        let text = if keep_formatting {
            page.clone()
        } else {
            book_format::strip(page)
        };
        out.push_str(text.trim_end_matches('\n'));
        out.push('\n');
    }
    out
}

/// A file name that is safe on every platform.
fn safe_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "book".to_owned()
    } else {
        name.chars().take(40).collect()
    }
}

/// Writes the export under `dir`, as `<name>-<time>.txt`. Returns the path.
pub fn write_export(dir: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut path = dir.join(format!("{}-{secs}.txt", safe_name(name)));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{}-{secs}-{n}.txt", safe_name(name)));
        n += 1;
    }
    std::fs::write(&path, text)?;
    Ok(path)
}

/// The `.txt` files in `dir`, newest first, as file names.
pub fn list_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.to_lowercase().ends_with(".txt") || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let time = entry.metadata().ok()?.modified().ok()?;
            Some((time, name))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    files.into_iter().map(|(_, name)| name).collect()
}

/// Reads a book file; at most 1 MiB, which is more than 100 full pages.
pub fn read_file(dir: &Path, name: &str) -> std::io::Result<String> {
    // The name comes from `list_files`, but never let it leave `dir`.
    let name = Path::new(name)
        .file_name()
        .ok_or_else(|| std::io::Error::other("no file name"))?;
    let bytes = std::fs::read(dir.join(name))?;
    let bytes = &bytes[..bytes.len().min(1 << 20)];
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// The limits a page has to fit.
#[derive(Clone, Copy)]
pub struct Limits {
    pub chars: usize,
    pub lines: usize,
    pub width: f32,
    pub pages: usize,
}

fn fits(page: &str, limits: Limits, width: &dyn Fn(&str) -> f32) -> bool {
    utf16_len(page) <= limits.chars && split_lines(page, limits.width, width).len() <= limits.lines
}

/// Cuts `text` into pages. A file written by [`export_text`] keeps its pages
/// (each cut further only if it does not fit); other text flows from page to
/// page at word breaks. `§` codes carry onto the next page when a page ends
/// inside a styled run. At most `limits.pages` pages come back.
pub fn split_into_pages(text: &str, limits: Limits, width: &dyn Fn(&str) -> f32) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut sources: Vec<String> = Vec::new();
    let mut marked = false;
    let mut current = String::new();
    let mut lines_in_current = 0;
    for line in text.split('\n') {
        // Stripped in turn: `=== Page ===` ends with the suffix and starts
        // with the prefix through the same space, and slicing between them
        // panicked.
        let is_marker = line
            .strip_prefix(MARKER_PREFIX)
            .and_then(|rest| rest.strip_suffix(MARKER_SUFFIX))
            .is_some_and(|digits| digits.chars().all(|c| c.is_ascii_digit()));
        if is_marker {
            if marked {
                sources.push(std::mem::take(&mut current));
            }
            marked = true;
            current.clear();
            lines_in_current = 0;
        } else {
            if lines_in_current > 0 {
                current.push('\n');
            }
            current.push_str(line);
            lines_in_current += 1;
        }
    }
    if marked {
        sources.push(current);
    } else {
        sources = vec![current];
    }

    let mut pages: Vec<String> = Vec::new();
    for source in sources {
        let source = if marked {
            source.trim_end_matches('\n').to_owned()
        } else {
            source
        };
        flow(&source, limits, width, &mut pages);
        if pages.len() >= limits.pages {
            break;
        }
    }
    pages.truncate(limits.pages);
    while pages.len() > 1 && pages.last().is_some_and(String::is_empty) {
        pages.pop();
    }
    if pages.is_empty() {
        pages.push(String::new());
    }
    pages
}

/// Appends `source` as one or more pages.
fn flow(source: &str, limits: Limits, width: &dyn Fn(&str) -> f32, pages: &mut Vec<String>) {
    let mut page = String::new();
    // The style a page starts in, from the one before.
    let mut carried = String::new();
    // Tokens: a word with the whitespace after it, or a newline on its own.
    let mut tokens: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut in_word = false;
    for (i, c) in source.char_indices() {
        if c == '\n' {
            if start < i {
                tokens.push(&source[start..i]);
            }
            tokens.push("\n");
            start = i + 1;
            in_word = false;
        } else if c.is_whitespace() {
            in_word = false;
        } else if !in_word && start < i {
            tokens.push(&source[start..i]);
            start = i;
            in_word = true;
        } else {
            in_word = true;
        }
    }
    if start < source.len() {
        tokens.push(&source[start..]);
    }

    let finish = |page: &mut String, carried: &mut String, pages: &mut Vec<String>| {
        let done = std::mem::take(page);
        *carried = book_format::prefix_at(&done, done.len());
        pages.push(done);
        page.push_str(carried);
    };
    for token in tokens {
        if pages.len() >= limits.pages {
            return;
        }
        let mut candidate = page.clone();
        candidate.push_str(token);
        if fits(&candidate, limits, width) {
            page = candidate;
            continue;
        }
        // It did not fit: a new page, unless this one is empty, in which case
        // the token itself is too long and is cut by characters.
        if page.chars().count() > carried.chars().count() && token != "\n" {
            finish(&mut page, &mut carried, pages);
            let mut again = page.clone();
            again.push_str(token);
            if fits(&again, limits, width) {
                page = again;
                continue;
            }
        } else if token == "\n" {
            finish(&mut page, &mut carried, pages);
            continue;
        }
        for c in token.chars() {
            let mut candidate = page.clone();
            candidate.push(c);
            if !fits(&candidate, limits, width) {
                if pages.len() + 1 >= limits.pages {
                    return;
                }
                finish(&mut page, &mut carried, pages);
                page.push(c);
            } else {
                page = candidate;
            }
        }
    }
    if !page.is_empty() || pages.is_empty() {
        let done = if page == carried { String::new() } else { page };
        pages.push(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(s: &str) -> f32 {
        crate::ui::book_format::strip(s).chars().count() as f32 * 6.0
    }

    fn limits() -> Limits {
        Limits {
            chars: 1024,
            lines: 14,
            width: 114.0,
            pages: 100,
        }
    }

    #[test]
    fn export_then_import_gives_the_same_pages() {
        let pages = vec![
            "one\ntwo".to_owned(),
            "\u{a7}lthree".to_owned(),
            "".to_owned(),
        ];
        let text = export_text(&pages, true);
        assert!(text.starts_with("=== Page 1 ===\n"));
        let back = split_into_pages(&text, limits(), &width);
        assert_eq!(back[0], "one\ntwo");
        assert_eq!(back[1], "\u{a7}lthree");
        let plain = export_text(&pages, false);
        assert!(!plain.contains('\u{a7}'));
    }

    #[test]
    fn a_marker_with_no_number_is_text() {
        let pages = split_into_pages("=== Page ===\nhello", limits(), &width);
        assert_eq!(pages, vec!["=== Page ===\nhello".to_owned()]);
    }

    #[test]
    fn plain_text_flows_within_the_limits() {
        let words: Vec<String> = (0..600).map(|i| format!("word{i}")).collect();
        let text = words.join(" ");
        let pages = split_into_pages(&text, limits(), &width);
        assert!(pages.len() > 3);
        for page in &pages {
            assert!(utf16_len(page) <= 1024, "{}", utf16_len(page));
            assert!(split_lines(page, 114.0, &width).len() <= 14);
        }
        // Nothing was lost: the words come back in order.
        let joined = pages.join(" ");
        let got: Vec<&str> = joined.split_whitespace().collect();
        assert_eq!(got.len(), 600);
        assert_eq!(got[599], "word599");
    }

    #[test]
    fn a_very_long_word_is_cut_by_characters() {
        let text = "x".repeat(3000);
        let pages = split_into_pages(&text, limits(), &width);
        assert!(
            pages
                .iter()
                .all(|p| split_lines(p, 114.0, &width).len() <= 14)
        );
        assert_eq!(pages.concat().len(), 3000);
    }

    #[test]
    fn at_most_the_page_limit() {
        let text = "a\n".repeat(5000);
        let l = Limits {
            pages: 5,
            ..limits()
        };
        assert_eq!(split_into_pages(&text, l, &width).len(), 5);
    }

    #[test]
    fn a_style_carries_onto_the_next_page() {
        let text = format!("\u{a7}c{}", "word ".repeat(300));
        let pages = split_into_pages(&text, limits(), &width);
        assert!(pages.len() > 1);
        assert!(pages[1].starts_with("\u{a7}c"));
    }

    #[test]
    fn export_files_are_written_and_listed() {
        let dir = std::env::temp_dir().join(format!("eternal-books-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = write_export(&dir, "My: Book", "hi").expect("write");
        assert!(
            path.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("My_ Book-"))
        );
        let files = list_files(&dir);
        assert_eq!(files.len(), 1);
        assert_eq!(read_file(&dir, &files[0]).expect("read"), "hi");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
