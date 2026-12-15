//! The cleaner behind epub-2-eleven: read an EPUB, work out which parts are the book and which are
//! furniture, and write a clean EPUB 3 holding just the text a voice should read. Nothing here
//! touches the network.

pub mod classify;
pub mod epub;
pub mod export;
pub mod markup;
pub mod model;
pub mod presets;
pub mod render;
pub mod text;
pub mod tree;
pub mod xmlutil;

use std::path::Path;

pub use classify::classify_book;
pub use epub::{parse_epub, parse_epub_with};
pub use export::{destination_for, export_epub};
pub use model::{Book, Chapter, EpubError, ErrorKind, Limits, Mark};
pub use presets::{Overrides, PRESETS, Preset, block_drop, chapter_drop, is_included};
pub use render::{chapter_preview, spoken_document, spoken_text};

/// Reads and classifies a book, ready to preview and export.
pub fn open_book(path: &Path) -> Result<Book, EpubError> {
    let mut book = parse_epub(path)?;
    classify_book(&mut book);
    Ok(book)
}
