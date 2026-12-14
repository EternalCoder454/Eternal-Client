//! Eternal: the book components the book screens read: a writable book's
//! pages and a written book's title, author and pages (vanilla
//! `WritableBookContent` and `WrittenBookContent`).

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::wire::write_utf;
use pomme_registry::builtin::DataComponentKind;

use super::Component;
use super::codec::{Text, write_bool, write_list, write_var_i32};
use crate::hash::{Names, Value};

/// A value and the form a text filter left of it (`Filterable`), as a
/// network codec sends them: the raw one, then an optional filtered one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filterable<T> {
    pub raw: T,
    pub filtered: Option<T>,
}

impl<T> Filterable<T> {
    /// `Filterable.get`: the filtered form when filtering is on and there is
    /// one.
    pub fn get(&self, filtering: bool) -> &T {
        match (&self.filtered, filtering) {
            (Some(filtered), true) => filtered,
            _ => &self.raw,
        }
    }

    fn read(r: &mut Reader, read: impl Fn(&mut Reader) -> DecodeResult<T>) -> DecodeResult<Self> {
        let raw = read(r)?;
        let filtered = r.optional(&read)?;
        Ok(Self { raw, filtered })
    }

    fn write(&self, buf: &mut Vec<u8>, write: impl Fn(&mut Vec<u8>, &T)) {
        write(buf, &self.raw);
        write_bool(buf, self.filtered.is_some());
        if let Some(filtered) = &self.filtered {
            write(buf, filtered);
        }
    }
}

/// `WritableBookContent.PAGE_EDIT_LENGTH`.
pub const PAGE_EDIT_LENGTH: usize = 1024;
/// `WritableBookContent.MAX_PAGES`.
pub const MAX_PAGES: usize = 100;
/// `WrittenBookContent.TITLE_MAX_LENGTH`.
pub const TITLE_MAX_LENGTH: usize = 32;

/// Vanilla `WritableBookContent`: a book and quill's pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WritableBookContent {
    pub pages: Vec<Filterable<String>>,
}

impl WritableBookContent {
    /// The pages as one of the two forms shows them.
    pub fn page_texts(&self, filtering: bool) -> Vec<String> {
        self.pages
            .iter()
            .map(|page| page.get(filtering).clone())
            .collect()
    }

    /// The content of plain, unfiltered pages.
    pub fn of_pages(pages: impl IntoIterator<Item = String>) -> Self {
        Self {
            pages: pages
                .into_iter()
                .map(|raw| Filterable {
                    raw,
                    filtered: None,
                })
                .collect(),
        }
    }
}

fn read_page(r: &mut Reader) -> DecodeResult<String> {
    Ok(r.utf(PAGE_EDIT_LENGTH)?.to_owned())
}

impl Component for WritableBookContent {
    const KIND: DataComponentKind = DataComponentKind::WritableBookContent;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let pages = r.list(MAX_PAGES, |r| Filterable::read(r, read_page))?;
        Ok(Self { pages })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.pages, |buf, page| {
            page.write(buf, |buf, text| write_utf(buf, text));
        });
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        super::forms::value_of(Self::KIND, &self.to_bytes(), names)
    }
}

/// Vanilla `WrittenBookContent`: a signed book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenBookContent {
    pub title: Filterable<String>,
    pub author: String,
    pub generation: i32,
    pub pages: Vec<Filterable<Text>>,
    pub resolved: bool,
}

impl Component for WrittenBookContent {
    const KIND: DataComponentKind = DataComponentKind::WrittenBookContent;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let title = Filterable::read(r, |r| Ok(r.utf(TITLE_MAX_LENGTH)?.to_owned()))?;
        let author = r.utf(pomme_protocol::codec::MAX_STRING_LENGTH)?.to_owned();
        let generation = r.var_i32()?;
        let pages = r.list(usize::MAX, |r| Filterable::read(r, Text::read))?;
        let resolved = r.bool()?;
        Ok(Self {
            title,
            author,
            generation,
            pages,
            resolved,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.title.write(buf, |buf, title| write_utf(buf, title));
        write_utf(buf, &self.author);
        write_var_i32(buf, self.generation);
        write_list(buf, &self.pages, |buf, page| {
            page.write(buf, |buf, text| text.write(buf));
        });
        write_bool(buf, self.resolved);
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        super::forms::value_of(Self::KIND, &self.to_bytes(), names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_writable_book_round_trips() {
        let book = WritableBookContent::of_pages(["one".to_owned(), String::new()]);
        let bytes = book.to_bytes();
        assert_eq!(WritableBookContent::from_bytes(&bytes), Some(book));
    }

    #[test]
    fn a_written_book_reads_vanillas_wire_form() {
        // The `written_book_content` codec fixture.
        let bytes = [
            5, b'T', b'i', b't', b'l', b'e', 0, 6, b'A', b'u', b't', b'h', b'o', b'r', 2, 1, 10, 8,
            0, 4, b't', b'e', b'x', b't', 0, 4, b'p', b'a', b'g', b'e', 1, 0, 4, b'b', b'o', b'l',
            b'd', 1, 0, 0, 1,
        ];
        let book = WrittenBookContent::from_bytes(&bytes).expect("reads");
        assert_eq!(book.title.raw, "Title");
        assert_eq!(book.author, "Author");
        assert_eq!(book.generation, 2);
        assert_eq!(book.pages.len(), 1);
        assert!(book.resolved);
        assert_eq!(&*book.to_bytes(), &bytes);
    }
}
