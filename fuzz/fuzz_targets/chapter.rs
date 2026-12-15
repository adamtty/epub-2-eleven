//! A chapter's markup: whatever a stranger's XHTML holds, reading, previewing and exporting it
//! must work or fail cleanly.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "common.rs"]
mod common;

const OPF: &[u8] = br#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">x</dc:identifier>
<dc:title>Fuzz</dc:title><dc:language>en</dc:language></metadata>
<manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>
<item id="d" href="d.xhtml" media-type="application/xhtml+xml"/></manifest>
<spine><itemref idref="c"/><itemref idref="d"/></spine></package>"#;

fuzz_target!(|chapter: &[u8]| {
    // the same chapter twice, so the repeated-header detection has something to compare
    common::write_epub(&[
        ("OEBPS/content.opf", OPF),
        ("OEBPS/c.xhtml", chapter),
        ("OEBPS/d.xhtml", chapter),
    ]);
    common::exercise(&common::source());
});
