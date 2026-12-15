//! Books, chapters, and the errors the cleaner shows to a person.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;

use crate::tree::Tree;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Drm,
    FixedLayout,
    Other,
}

/// A book this tool won't clean, or an export that failed, with a message safe to show.
#[derive(Clone, Debug)]
pub struct EpubError {
    pub kind: ErrorKind,
    pub message: String,
}

impl EpubError {
    pub fn new(message: impl Into<String>) -> Self {
        EpubError {
            kind: ErrorKind::Other,
            message: message.into(),
        }
    }

    pub fn drm(message: impl Into<String>) -> Self {
        EpubError {
            kind: ErrorKind::Drm,
            message: message.into(),
        }
    }

    pub fn fixed_layout(message: impl Into<String>) -> Self {
        EpubError {
            kind: ErrorKind::FixedLayout,
            message: message.into(),
        }
    }
}

impl fmt::Display for EpubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EpubError {}

/// How much of a book will be read. A small EPUB can claim to unpack into gigabytes, and a small
/// document can hold hundreds of thousands of tiny elements; these caps keep both in bounds.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Bytes for any one file inside the EPUB, unpacked.
    pub max_member: u64,
    /// Bytes for the whole book, unpacked.
    pub max_total: u64,
    /// Nodes in any one document.
    pub max_document_nodes: usize,
    /// Nodes in all the chapters kept for a book.
    pub max_book_nodes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_member: 64 * 1024 * 1024,
            max_total: 512 * 1024 * 1024,
            max_document_nodes: 50_000,
            max_book_nodes: 200_000,
        }
    }
}

/// One toggleable piece of a chapter: a paragraph, a page number, a note.
#[derive(Clone, Debug)]
pub struct Mark {
    pub id: String,
    pub kind: String,
    pub reason: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Chapter {
    pub id: String,
    pub href: String,
    pub heading: String,
    pub role: String,
    pub reason: String,
    pub tree: Tree,
    /// "image" for a spine item that's a picture rather than a document.
    pub spine_kind: String,
    pub marks: Vec<Mark>,
    pub original_chars: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Book {
    pub source_path: PathBuf,
    pub title: String,
    pub author: String,
    pub language: String,
    pub chapters: Vec<Chapter>,
    pub guide: HashMap<String, String>,
    pub landmarks: HashMap<String, String>,
    pub nav_labels: HashMap<String, String>,
    /// The name the export is based on: `<stem>-elevenlabs.epub`.
    pub export_stem: String,
    pub unique_identifier: String,
    /// The package's `<metadata>` element as XML, carried into the export.
    pub metadata_xml: String,
    pub cover_media: String,
    pub cover_bytes: Vec<u8>,
}
