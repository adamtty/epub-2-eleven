//! The package document and navigation: the input is the OPF and the nav document, split at the
//! first NUL byte. Manifest paths, spine references, guide entries, cover lookups and the table of
//! contents all come from it, so a hostile package must read or fail cleanly, never reach outside
//! the zip.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "common.rs"]
mod common;

const CHAPTERS: &[(&str, &[u8])] = &[
    (
        "OEBPS/text/cover.xhtml",
        br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><img src="../images/cover.png" alt="Cover"/></body></html>"#,
    ),
    (
        "OEBPS/text/c1.xhtml",
        br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>One</h1><p>First words.</p><p>12</p></body></html>"#,
    ),
    (
        "OEBPS/text/c2.xhtml",
        br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>Contents</h1><p>One</p></body></html>"#,
    ),
    ("OEBPS/images/cover.png", b"\x89PNG\r\n\x1a\nnot-really"),
];

fuzz_target!(|data: &[u8]| {
    let (opf, nav) = match data.iter().position(|&b| b == 0) {
        Some(nul) => (&data[..nul], &data[nul + 1..]),
        None => (data, &b""[..]),
    };
    let mut members = vec![
        ("OEBPS/content.opf", opf),
        ("OEBPS/nav.xhtml", nav),
        ("OEBPS/toc.ncx", nav),
    ];
    members.extend_from_slice(CHAPTERS);
    common::write_epub(&members);
    common::exercise(&common::source());
});
