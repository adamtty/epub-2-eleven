//! Prints what the cleaner makes of a book as JSON, and optionally exports it: a check that the Rust
//! cleaner reads books the way the original Python one did.
//!
//!     cargo run -p epub-2-eleven-core --example dump -- book.epub [export.epub]

use std::path::Path;

use epubclean::{Overrides, Preset, export_epub, open_book, spoken_document};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: dump book.epub [export.epub]");
        std::process::exit(2);
    };
    let book = match open_book(Path::new(path)) {
        Ok(book) => book,
        Err(e) => {
            println!("{}", json!({ "error": e.message }));
            return;
        }
    };
    let none = Overrides::new();
    let (narration, counts) = spoken_document(&book, Preset::Narration, &none);
    let (conservative, _) = spoken_document(&book, Preset::Conservative, &none);
    let chapters: Vec<_> = book
        .chapters
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "href": c.href, "heading": c.heading, "role": c.role, "reason": c.reason,
                "original_chars": c.original_chars,
                "marks": c.marks.iter().map(|m| json!([m.id, m.kind, m.reason, m.text])).collect::<Vec<_>>(),
            })
        })
        .collect();
    let out = json!({
        "title": book.title, "author": book.author, "language": book.language,
        "cover_media": book.cover_media, "cover_len": book.cover_bytes.len(),
        "chapters": chapters,
        "narration": narration, "conservative": conservative,
        "counts": counts.iter().map(|(id, n)| json!([id, n])).collect::<Vec<_>>(),
    });
    println!("{out}");
    if let Some(dest) = args.get(1)
        && let Err(e) = export_epub(&book, Path::new(dest), Preset::Narration, &none)
    {
        eprintln!("export failed: {e}");
    }
}
