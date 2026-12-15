//! Which roles and block kinds each preset leaves out.

use std::collections::HashMap;

use crate::model::EpubError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Preset {
    /// Reads only the book: front and back matter, notes and captions are left out.
    #[default]
    Narration,
    /// Keeps everything a reader might want read, dropping only page furniture.
    Conservative,
}

pub const PRESETS: [Preset; 2] = [Preset::Narration, Preset::Conservative];

impl Preset {
    pub fn name(self) -> &'static str {
        match self {
            Preset::Narration => "narration",
            Preset::Conservative => "conservative",
        }
    }

    pub fn parse(name: &str) -> Result<Self, EpubError> {
        match name {
            "narration" => Ok(Preset::Narration),
            "conservative" => Ok(Preset::Conservative),
            _ => Err(EpubError::new(
                "Unknown preset. Choose narration or conservative.",
            )),
        }
    }
}

/// Cover, title, copyright, contents, and publisher colophon.
const STRUCTURAL_ROLES: [&str; 5] = ["cover", "titlepage", "copyright", "toc", "colophon"];

/// Narration also skips matter around the book. Prologue and epilogue stay.
const NARRATION_ROLES: [&str; 12] = [
    "dedication",
    "preface",
    "foreword",
    "introduction",
    "acknowledgments",
    "also-by",
    "about-author",
    "index",
    "glossary",
    "bibliography",
    "afterword",
    "notes",
];

const STRUCTURAL_KINDS: [&str; 5] = ["page-number", "header", "footer", "pagebreak", "reference"];

const NARRATION_KINDS: [&str; 4] = ["footnote", "noteref", "caption", "image"];

pub fn chapter_drop(role: &str, preset: Preset) -> bool {
    STRUCTURAL_ROLES.contains(&role)
        || (preset == Preset::Narration && NARRATION_ROLES.contains(&role))
}

pub fn block_drop(kind: &str, preset: Preset) -> bool {
    if kind == "prose" {
        return false;
    }
    STRUCTURAL_KINDS.contains(&kind)
        || (preset == Preset::Narration && NARRATION_KINDS.contains(&kind))
}

/// Choices a person made by hand: a chapter or block id, and whether it's kept.
pub type Overrides = HashMap<String, bool>;

pub fn is_included(id: &str, suggested_drop: bool, overrides: &Overrides) -> bool {
    match overrides.get(id) {
        Some(&keep) => keep,
        None => !suggested_drop,
    }
}
