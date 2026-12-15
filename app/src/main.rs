// epub-2-eleven: strip the furniture from an EPUB so ElevenLabs reads the book, and nothing else.
// This is the window; the cleaning is in epub-2-eleven-core (the `epubclean` crate), which never
// touches the network.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use epubclean::render::{ParaStyle, Paragraph};
use epubclean::{
    Book, Overrides, Preset, block_drop, chapter_drop, chapter_preview, destination_for,
    export_epub, is_included, open_book, spoken_document,
};
use gpui::{
    App, Bounds, ClipboardItem, Context, Div, ExternalPaths, FocusHandle, FontStyle, FontWeight,
    HighlightStyle, InteractiveText, KeyBinding, ListAlignment, ListState, Menu, MenuItem,
    PathPromptOptions, Role, SharedString, Stateful, StrikethroughStyle, StyledText,
    SystemMenuType, Task, TitlebarOptions, Toggled, Window, WindowBounds, WindowOptions, actions,
    div, list, prelude::*, px, relative, rgb, size, text,
};
use gpui_platform::application;

actions!(
    epub_2_eleven,
    [
        OpenBook,
        ExportBook,
        CloseWindow,
        Quit,
        FocusNext,
        FocusPrev,
        ShowChapter,
        ShowVoice,
        UseNarration,
        UseConservative,
        NextChapter,
        PrevChapter,
        ToggleChapter,
    ]
);

/// How long after the last click the spoken text is worked out again.
const RECOUNT_AFTER: Duration = Duration::from_millis(120);

mod colors {
    pub const BG: u32 = 0xf3f1ec;
    pub const SURFACE: u32 = 0xfffcf8;
    pub const INK: u32 = 0x1c1b19;
    pub const MUTED: u32 = 0x6f6a63;
    pub const FAINT: u32 = 0x8d877e;
    pub const LINE: u32 = 0xe4dfd6;
    pub const LINE_STRONG: u32 = 0xd4cec3;
    pub const PAPER_INK: u32 = 0x221f1b;
    pub const HOVER: u32 = 0xf7f4ee;
    pub const SEGMENTS: u32 = 0xe9e5dd;
    pub const BADGE: u32 = 0xece8e1;
    pub const BADGE_INK: u32 = 0x5e584f;
    pub const STRUCK_INK: u32 = 0xa39890;
    pub const STRUCK_LINE: u32 = 0xc8b2ab;
    pub const DANGER: u32 = 0x8d2f2f;
    pub const DANGER_BG: u32 = 0xfdeceb;
    pub const DANGER_LINE: u32 = 0xf3cfcb;
    pub const GOOD: u32 = 0x2f6a45;
    pub const WARN_BG: u32 = 0xf3e6e1;
    pub const WARN_INK: u32 = 0x8a5348;
    pub const PRIMARY_HOVER: u32 = 0x2a2926;
    pub const ON_PRIMARY: u32 = 0xf7f4ee;
    pub const FOCUS: u32 = 0x1c1b19;
}

const SERIF: &str = "Iowan Old Style";

/// Why narration leaves a chapter out, for the roles people most often want back.
fn hint(role: &str) -> Option<&'static str> {
    Some(match role {
        "introduction" => "Left out of narration. Turn it on if this one is part of the book.",
        "afterword" => "Left out of narration. Turn it on if you want it read.",
        "preface" | "foreword" | "dedication" | "acknowledgments" => "Left out of narration.",
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Chapter,
    Voice,
}

/// The text the voice reads with the current choices, split into paragraphs to show.
struct Spoken {
    paragraphs: Arc<Vec<SharedString>>,
    text: Arc<String>,
    chars: usize,
}

struct BookWindow {
    focus: FocusHandle,
    book: Option<Arc<Book>>,
    preset: Preset,
    overrides: Overrides,
    selected: usize,
    tab: Tab,
    /// Chapter previews already worked out, by chapter index.
    previews: HashMap<usize, Arc<Vec<Paragraph>>>,
    chapters_list: ListState,
    preview_list: ListState,
    voice_list: ListState,
    spoken: Option<Spoken>,
    /// Bumped on every change; a recount that finishes after a newer change is thrown away.
    generation: u64,
    recount: Option<Task<()>>,
    /// The name of the book being read, while it's being read.
    opening: Option<SharedString>,
    exporting: bool,
    error: Option<SharedString>,
    exported: Option<PathBuf>,
}

impl BookWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        BookWindow {
            focus,
            book: None,
            preset: Preset::Narration,
            overrides: Overrides::new(),
            selected: 0,
            tab: Tab::Chapter,
            previews: HashMap::new(),
            chapters_list: ListState::new(0, ListAlignment::Top, px(400.)),
            preview_list: ListState::new(0, ListAlignment::Top, px(800.)),
            voice_list: ListState::new(0, ListAlignment::Top, px(800.)),
            spoken: None,
            generation: 0,
            recount: None,
            opening: None,
            exporting: false,
            error: None,
            exported: None,
        }
    }

    // ---- choices -----------------------------------------------------------------------------

    fn chapter_included(&self, index: usize) -> bool {
        let Some(book) = &self.book else { return false };
        let chapter = &book.chapters[index];
        is_included(
            &chapter.id,
            chapter_drop(&chapter.role, self.preset),
            &self.overrides,
        )
    }

    fn mark_included(&self, chapter: usize, mark: usize) -> bool {
        let Some(book) = &self.book else { return false };
        let mark = &book.chapters[chapter].marks[mark];
        is_included(
            &mark.id,
            block_drop(&mark.kind, self.preset),
            &self.overrides,
        )
    }

    fn toggle_chapter(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        let keep = !self.chapter_included(index);
        self.overrides.insert(book.chapters[index].id.clone(), keep);
        self.changed(cx);
    }

    fn toggle_mark(&mut self, chapter: usize, mark: usize, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        let keep = !self.mark_included(chapter, mark);
        self.overrides
            .insert(book.chapters[chapter].marks[mark].id.clone(), keep);
        self.changed(cx);
    }

    fn set_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        if self.preset != preset {
            self.preset = preset;
            self.changed(cx);
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        if index >= book.chapters.len() {
            return;
        }
        self.selected = index;
        let count = self.preview(index).len();
        self.preview_list.reset(count.max(1) + 1);
        self.chapters_list.scroll_to_reveal_item(index);
        cx.notify();
    }

    fn preview(&mut self, index: usize) -> Arc<Vec<Paragraph>> {
        let Some(book) = &self.book else {
            return Arc::default();
        };
        self.previews
            .entry(index)
            .or_insert_with(|| Arc::new(chapter_preview(&book.chapters[index])))
            .clone()
    }

    /// The choices changed: redraw now, and work out the spoken text again once the clicking stops.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.exported = None;
        self.generation += 1;
        let generation = self.generation;
        let Some(book) = self.book.clone() else {
            return;
        };
        let (preset, overrides) = (self.preset, self.overrides.clone());
        let pause = cx.background_executor().timer(RECOUNT_AFTER);
        self.recount = Some(cx.spawn(async move |this, cx| {
            pause.await;
            let spoken = cx
                .background_spawn(async move { make_spoken(&book, preset, &overrides) })
                .await;
            this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.voice_list.reset(spoken.paragraphs.len().max(1));
                    this.spoken = Some(spoken);
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    // ---- opening and exporting ---------------------------------------------------------------

    fn choose_book(&mut self, cx: &mut Context<Self>) {
        if self.opening.is_some() {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                this.update(cx, |this, cx| this.open(path, cx)).ok();
            }
        })
        .detach();
    }

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.opening.is_some() {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.opening = Some(name.into());
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_spawn(async move {
                    let book = open_book(&path)?;
                    let spoken = make_spoken(&book, Preset::Narration, &Overrides::new());
                    Ok::<_, epubclean::EpubError>((book, spoken))
                })
                .await;
            this.update(cx, |this, cx| {
                this.opening = None;
                match opened {
                    Ok((book, spoken)) => this.accept(book, spoken, cx),
                    Err(e) => this.error = Some(e.message.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn accept(&mut self, book: Book, spoken: Spoken, cx: &mut Context<Self>) {
        self.preset = Preset::Narration;
        self.overrides.clear();
        self.previews.clear();
        self.exported = None;
        self.generation += 1;
        self.recount = None;
        self.tab = Tab::Chapter;
        self.chapters_list.reset(book.chapters.len());
        self.voice_list.reset(spoken.paragraphs.len().max(1));
        self.spoken = Some(spoken);
        self.book = Some(Arc::new(book));
        let first = (0..self.book.as_ref().map_or(0, |b| b.chapters.len()))
            .find(|&i| self.chapter_included(i))
            .unwrap_or(0);
        self.chapters_list.scroll_to_reveal_item(0);
        self.select(first, cx);
    }

    fn can_export(&self) -> bool {
        self.book.is_some() && !self.exporting && self.spoken.as_ref().is_some_and(|s| s.chars > 0)
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        if !self.can_export() {
            return;
        }
        let Some(book) = self.book.clone() else {
            return;
        };
        let (preset, overrides) = (self.preset, self.overrides.clone());
        self.exporting = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let written = cx
                .background_spawn(async move {
                    export_epub(&book, &destination_for(&book), preset, &overrides)
                })
                .await;
            this.update(cx, |this, cx| {
                this.exporting = false;
                match written {
                    Ok(path) => this.exported = Some(path),
                    Err(e) => this.error = Some(e.message.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ---- rendering ---------------------------------------------------------------------------

    fn render_top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, meta): (SharedString, SharedString) = match &self.book {
            Some(book) => {
                let source = book
                    .source_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let who: Vec<&str> = [book.author.as_str(), book.language.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                let title = if book.title.is_empty() { "Untitled" } else { &book.title };
                let meta = if who.is_empty() {
                    source
                } else {
                    format!("{} · {source}", who.join(" · "))
                };
                (title.to_string().into(), meta.into())
            }
            None => (
                "Prepare an EPUB for ElevenLabs".into(),
                "Page numbers, running heads, and citation marks come out. The cover and title stay."
                    .into(),
            ),
        };
        div()
            .id("top")
            .role(Role::Banner)
            .flex()
            .items_center()
            .justify_between()
            .gap_5()
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(rgb(colors::LINE))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_4()
                    .min_w_0()
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors::FAINT))
                            .child(text!(id = "brand", "EPUB-2-ELEVEN")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("book-title")
                                    .role(Role::Heading)
                                    .aria_level(1)
                                    .font_family(SERIF)
                                    .text_size(px(19.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(text!(id = "book-title-text", title)),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(rgb(colors::MUTED))
                                    .truncate()
                                    .child(text!(id = "book-meta", meta)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .when(self.book.is_some(), |row| {
                        row.child(self.render_presets(cx))
                    })
                    .child(
                        button("open", "Open", Kind::Primary, self.opening.is_none())
                            .when(self.opening.is_none(), |b| {
                                b.on_click(cx.listener(|this, _, _, cx| this.choose_book(cx)))
                            }),
                    ),
            )
    }

    fn render_presets(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let options = [
            (Preset::Narration, "Narration"),
            (Preset::Conservative, "Conservative"),
        ];
        segmented("presets", "Preset", Role::RadioGroup).children(
            options.into_iter().enumerate().map(|(i, (preset, label))| {
                segment(
                    ("preset", i),
                    label,
                    self.preset == preset,
                    Role::RadioButton,
                )
                .aria_position_in_set(i + 1)
                .aria_size_of_set(2)
                .on_click(cx.listener(move |this, _, _, cx| this.set_preset(preset, cx)))
            }),
        )
    }

    fn render_error(&self) -> Option<impl IntoElement> {
        let error = self.error.clone()?;
        Some(
            div()
                .id("error")
                .role(Role::Alert)
                .px_5()
                .py_2()
                .bg(rgb(colors::DANGER_BG))
                .text_color(rgb(colors::DANGER))
                .border_b_1()
                .border_color(rgb(colors::DANGER_LINE))
                .child(text!(id = "error-text", error)),
        )
    }

    fn render_empty(&self) -> impl IntoElement {
        let (kicker, title, body): (SharedString, SharedString, SharedString) = match &self.opening {
            Some(name) => (
                "Reading".into(),
                name.clone(),
                "Working out which parts are the book and which are furniture…".into(),
            ),
            None => (
                "Drop an EPUB".into(),
                "A clean book, ready to be read aloud.".into(),
                "Unlocked files only. The voice keeps the prose. ElevenLabs still gets the cover and the title. Press ⌘O to choose one.".into(),
            ),
        };
        div()
            .id("empty")
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p_8()
            .child(
                div()
                    .id("empty-card")
                    .w(px(576.))
                    .max_w_full()
                    .px_10()
                    .py_12()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .bg(rgb(colors::SURFACE))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(colors::LINE_STRONG))
                    .rounded(px(20.))
                    .shadow_sm()
                    .drag_over::<ExternalPaths>(|style, _, _, _| {
                        style.border_color(rgb(colors::INK))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors::FAINT))
                            .child(text!(id = "empty-kicker", kicker.to_uppercase())),
                    )
                    .child(
                        div()
                            .font_family(SERIF)
                            .text_size(px(38.))
                            .line_height(relative(1.15))
                            .text_center()
                            .text_color(rgb(colors::INK))
                            .child(text!(id = "empty-title", title)),
                    )
                    .child(
                        div()
                            .max_w(px(512.))
                            .text_center()
                            .text_color(rgb(colors::MUTED))
                            .child(text!(id = "empty-body", body)),
                    ),
            )
    }

    fn render_chapter_row(&self, index: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(book) = &self.book else {
            return div().into_any_element();
        };
        let chapter = &book.chapters[index];
        let on = self.chapter_included(index);
        let held = self.overrides.contains_key(&chapter.id);
        let selected = index == self.selected;
        let heading: SharedString = if chapter.heading.is_empty() {
            "Untitled".into()
        } else {
            chapter.heading.clone().into()
        };
        let hint = hint(&chapter.role).filter(|_| self.preset == Preset::Narration && !on);
        let this = cx.entity();
        let this2 = this.clone();
        div()
            .id(("chapter", index))
            .role(Role::ListItem)
            .aria_label(heading.clone())
            .aria_selected(selected)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(book.chapters.len())
            .px_2()
            .pb_1()
            .child(
                div()
                    .id(("chapter-row", index))
                    .flex()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|s| s.border_color(rgb(colors::FOCUS)))
                    .when(selected, |row| {
                        row.bg(rgb(colors::SURFACE)).border_color(rgb(colors::LINE))
                    })
                    .when(!selected, |row| row.hover(|s| s.bg(rgb(colors::HOVER))))
                    .on_click(move |_, _, cx| this.update(cx, |this, cx| this.select(index, cx)))
                    .child(
                        checkbox(("include", index), on, format!("Include {heading}")).on_click(
                            move |_, _, cx| {
                                cx.stop_propagation();
                                this2.update(cx, |this, cx| this.toggle_chapter(index, cx));
                            },
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(relative(1.3))
                                    .when(!on, |h| h.text_color(rgb(colors::FAINT)).line_through())
                                    .child(text!(id = ("chapter-heading", index), heading)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(12.))
                                    .text_color(rgb(colors::MUTED))
                                    .child(badge(("role", index), chapter.role.to_uppercase()))
                                    .when(held, |d| d.child(badge(("yours", index), "YOUR CHOICE")))
                                    .when(!chapter.reason.is_empty(), |d| {
                                        d.child(text!(
                                            id = ("chapter-reason", index),
                                            chapter.reason.clone()
                                        ))
                                    }),
                            )
                            .when_some(hint, |d, hint| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(colors::MUTED))
                                        .child(text!(id = ("chapter-hint", index), hint)),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(colors::FAINT))
                                    .child(text!(
                                        id = ("chapter-chars", index),
                                        format!(
                                            "{} characters in the file",
                                            thousands(chapter.original_chars)
                                        )
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_paragraph(
        &self,
        index: usize,
        para: &Paragraph,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let chapter_on = self.chapter_included(self.selected);
        let mut joined = String::new();
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut ranges = Vec::new();
        let mut targets = Vec::new();
        for run in &para.runs {
            let start = joined.len();
            joined.push_str(&run.text);
            let range = start..joined.len();
            let struck = !chapter_on
                || run
                    .marks
                    .iter()
                    .any(|&mark| !self.mark_included(self.selected, mark));
            let mut style = HighlightStyle::default();
            if run.italic {
                style.font_style = Some(FontStyle::Italic);
            }
            if run.bold {
                style.font_weight = Some(FontWeight::BOLD);
            }
            if run.raised && !struck {
                style.color = Some(rgb(colors::MUTED).into());
            }
            if struck {
                style.color = Some(rgb(colors::STRUCK_INK).into());
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(rgb(colors::STRUCK_LINE).into()),
                });
            }
            highlights.push((range.clone(), style));
            if let Some(&mark) = run.marks.last() {
                ranges.push(range);
                targets.push(mark);
            }
        }
        let selected = self.selected;
        let this = cx.entity();
        let styled = StyledText::new(joined).with_highlights(highlights);
        let body =
            InteractiveText::new(("para", index), styled).on_click(ranges, move |ix, _, cx| {
                if let Some(&mark) = targets.get(ix) {
                    this.update(cx, |this, cx| this.toggle_mark(selected, mark, cx));
                }
            });
        let (size, weight, top) = match para.style {
            ParaStyle::Heading(1) => (px(26.), FontWeight::MEDIUM, px(10.)),
            ParaStyle::Heading(2) => (px(22.), FontWeight::MEDIUM, px(8.)),
            ParaStyle::Heading(_) => (px(19.), FontWeight::MEDIUM, px(6.)),
            _ => (px(18.), FontWeight::NORMAL, px(0.)),
        };
        paper(
            index == 0,
            false,
            div()
                .pt(top)
                .pb(px(14.))
                .text_size(size)
                .font_weight(weight)
                .line_height(relative(if matches!(para.style, ParaStyle::Heading(_)) {
                    1.25
                } else {
                    1.6
                }))
                .when(para.style == ParaStyle::Quote, |d| {
                    d.pl_6().text_color(rgb(colors::MUTED))
                })
                .when(para.style == ParaStyle::ListItem, |d| d.pl_4())
                .when(para.style == ParaStyle::Pre, |d| {
                    d.font_family("Menlo")
                        .text_size(px(14.))
                        .line_height(relative(1.4))
                })
                .child(body),
        )
        .into_any_element()
    }

    fn render_stage(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            (Tab::Chapter, "Chapter"),
            (Tab::Voice, "What the voice reads"),
        ];
        let on = self.chapter_included(self.selected);
        let entity = cx.entity();
        div()
            .id("stage")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .pt_4()
                    .pb_2()
                    .child(segmented("tabs", "View", Role::TabList).children(
                        tabs.into_iter().enumerate().map(|(i, (tab, label))| {
                            segment(("tab", i), label, self.tab == tab, Role::Tab)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.tab = tab;
                                    cx.notify();
                                }))
                        }),
                    ))
                    .when(self.tab == Tab::Chapter, |d| {
                        d.child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgb(colors::MUTED))
                                .child(text!(
                                    id = "chapter-help",
                                    "Struck lines are left out. Click one to keep it."
                                )),
                        )
                        .when(!on, |d| {
                            d.child(
                                div()
                                    .id("chapter-banner")
                                    .role(Role::Status)
                                    .px_3()
                                    .py_1()
                                    .rounded(px(999.))
                                    .bg(rgb(colors::WARN_BG))
                                    .text_color(rgb(colors::WARN_INK))
                                    .text_size(px(13.))
                                    .child(text!(
                                        id = "chapter-banner-text",
                                        "This chapter is left out. Check it in the list to put it back."
                                    )),
                            )
                        })
                    }),
            )
            .child(match self.tab {
                Tab::Chapter => {
                    let preview = self.preview(self.selected);
                    let entity = entity.clone();
                    list(self.preview_list.clone(), move |ix, _window, cx| {
                        let preview = preview.clone();
                        if ix < preview.len() {
                            return entity.update(cx, |this, cx| this.render_paragraph(ix, &preview[ix], cx));
                        }
                        // the bottom of the paper, or the whole of it for a chapter with no text
                        let empty = preview.is_empty() && ix == 0;
                        paper(
                            empty,
                            !empty || preview.is_empty(),
                            div().when(empty, |d| {
                                d.pb_4()
                                    .text_color(rgb(colors::MUTED))
                                    .child(text!(id = "no-text", "This chapter has no text."))
                            }),
                        )
                        .into_any_element()
                    })
                    .flex_1()
                    .into_any_element()
                }
                Tab::Voice => {
                    let spoken = self.spoken.as_ref().map(|s| s.paragraphs.clone());
                    let has_text = self.spoken.as_ref().is_some_and(|s| !s.text.is_empty());
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div().flex().justify_center().pb_2().when(has_text, |d| {
                                d.child(
                                    button("copy-voice", "Copy text", Kind::Secondary, true).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(spoken) = &this.spoken {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    spoken.text.to_string(),
                                                ));
                                            }
                                        }),
                                    ),
                                )
                            }),
                        )
                        .child(
                            list(self.voice_list.clone(), move |ix, _window, _cx| {
                                let line: SharedString = match &spoken {
                                    Some(paragraphs) if !paragraphs.is_empty() => {
                                        paragraphs.get(ix).cloned().unwrap_or_default()
                                    }
                                    Some(_) => "Nothing in this selection would be read.".into(),
                                    None => "Working it out…".into(),
                                };
                                let last = spoken.as_ref().is_none_or(|p| ix + 1 >= p.len().max(1));
                                paper(
                                    ix == 0,
                                    last,
                                    div()
                                        .pb(px(14.))
                                        .text_size(px(18.))
                                        .line_height(relative(1.6))
                                        .child(line),
                                )
                                .into_any_element()
                            })
                            .flex_1(),
                        )
                        .into_any_element()
                }
            })
    }

    fn render_bottom(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts: SharedString = match (&self.book, &self.spoken) {
            (Some(book), Some(spoken)) => {
                let source: usize = book.chapters.iter().map(|c| c.original_chars).sum();
                format!(
                    "{} characters will be read · {} in the file. ElevenLabs bills by character.",
                    thousands(spoken.chars),
                    thousands(source)
                )
                .into()
            }
            (Some(_), None) => "Counting…".into(),
            _ => "No book open.".into(),
        };
        let exported = self.exported.clone();
        div()
            .id("bottom")
            .role(Role::ContentInfo)
            .flex()
            .items_center()
            .justify_between()
            .gap_5()
            .px_5()
            .py_3()
            .border_t_1()
            .border_color(rgb(colors::LINE))
            .child(
                div()
                    .id("counts")
                    .role(Role::Status)
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(rgb(colors::MUTED))
                    .child(text!(id = "counts-text", counts)),
            )
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .when_some(exported, |row, path| {
                        let shown = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        row.child(
                            div()
                                .id("export-path")
                                .role(Role::Status)
                                .min_w_0()
                                .max_w(px(360.))
                                .text_size(px(13.))
                                .text_color(rgb(colors::GOOD))
                                .truncate()
                                .child(text!(id = "export-path-text", format!("Wrote {shown}"))),
                        )
                        .child(
                            button("reveal", "Show in Finder", Kind::Secondary, true)
                                .on_click(move |_, _, cx| cx.reveal_path(&path)),
                        )
                    })
                    .child(
                        button(
                            "export",
                            if self.exporting {
                                "Exporting…"
                            } else {
                                "Export EPUB"
                            },
                            Kind::Primary,
                            self.can_export(),
                        )
                        .when(self.can_export(), |b| {
                            b.on_click(cx.listener(|this, _, _, cx| this.export(cx)))
                        }),
                    ),
            )
    }
}

impl Render for BookWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_book = self.book.is_some() && self.opening.is_none();
        let chapters = self.book.as_ref().map_or(0, |b| b.chapters.len());
        let entity = cx.entity();
        div()
            .id("root")
            .role(Role::Application)
            .aria_label("epub-2-eleven")
            .track_focus(&self.focus)
            .key_context("BookWindow")
            .on_action(cx.listener(|this, _: &OpenBook, _, cx| this.choose_book(cx)))
            .on_action(cx.listener(|this, _: &ExportBook, _, cx| this.export(cx)))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrev, window, cx| window.focus_prev(cx))
            .on_action(cx.listener(|this, _: &ShowChapter, _, cx| {
                this.tab = Tab::Chapter;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowVoice, _, cx| {
                this.tab = Tab::Voice;
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &UseNarration, _, cx| this.set_preset(Preset::Narration, cx)),
            )
            .on_action(cx.listener(|this, _: &UseConservative, _, cx| {
                this.set_preset(Preset::Conservative, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NextChapter, _, cx| this.select(this.selected + 1, cx)),
            )
            .on_action(cx.listener(|this, _: &PrevChapter, _, cx| {
                if this.selected > 0 {
                    this.select(this.selected - 1, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleChapter, _, cx| {
                if this.book.is_some() {
                    this.toggle_chapter(this.selected, cx)
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    this.open(path.clone(), cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors::BG))
            .text_color(rgb(colors::INK))
            .text_size(px(15.))
            .line_height(relative(1.45))
            .child(self.render_top(cx))
            .children(self.render_error())
            .child(if has_book {
                div()
                    .id("workspace")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .id("chapters")
                            .role(Role::List)
                            .aria_label("Chapters")
                            .w(px(320.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(rgb(colors::LINE))
                            .child(
                                div()
                                    .px_5()
                                    .pt_4()
                                    .pb_2()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(colors::FAINT))
                                    .child(text!(
                                        id = "chapters-label",
                                        format!("CHAPTERS · {chapters}")
                                    )),
                            )
                            .child(
                                list(self.chapters_list.clone(), move |ix, _window, cx| {
                                    entity.update(cx, |this, cx| this.render_chapter_row(ix, cx))
                                })
                                .flex_1(),
                            ),
                    )
                    .child(self.render_stage(cx))
                    .into_any_element()
            } else {
                self.render_empty().into_any_element()
            })
            .child(self.render_bottom(cx))
    }
}

fn make_spoken(book: &Book, preset: Preset, overrides: &Overrides) -> Spoken {
    let (text, _) = spoken_document(book, preset, overrides);
    let paragraphs = text
        .split("\n\n")
        .filter(|p| !p.is_empty())
        .map(|p| SharedString::from(p.to_string()))
        .collect();
    Spoken {
        chars: text.chars().count(),
        paragraphs: Arc::new(paragraphs),
        text: Arc::new(text),
    }
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// One horizontal slice of the paper the preview is printed on; the list draws it a slice at a time.
fn paper(first: bool, last: bool, content: impl IntoElement) -> Div {
    div().w_full().flex().justify_center().px_6().child(
        div()
            .w_full()
            .max_w(px(700.))
            .px_10()
            .bg(rgb(colors::SURFACE))
            .text_color(rgb(colors::PAPER_INK))
            .font_family(SERIF)
            .border_x_1()
            .border_color(rgb(colors::LINE))
            .when(first, |d| d.pt_10().border_t_1().rounded_t(px(18.)))
            .when(last, |d| d.pb_6().border_b_1().rounded_b(px(18.)).mb_8())
            .child(content),
    )
}

fn badge(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> impl IntoElement {
    let label = label.into();
    div()
        .id(id)
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(999.))
        .bg(rgb(colors::BADGE))
        .text_color(rgb(colors::BADGE_INK))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

fn checkbox(id: impl Into<gpui::ElementId>, checked: bool, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(SharedString::from(label))
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex_none()
        .mt(px(3.))
        .size(px(16.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if checked {
            colors::INK
        } else {
            colors::LINE_STRONG
        }))
        .bg(rgb(if checked {
            colors::INK
        } else {
            colors::SURFACE
        }))
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(colors::ON_PRIMARY))
        .text_size(px(11.))
        .cursor_pointer()
        .when(checked, |b| b.child("✓"))
}

fn segmented(id: &'static str, label: &'static str, role: Role) -> Stateful<Div> {
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(999.))
        .bg(rgb(colors::SEGMENTS))
}

fn segment(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    on: bool,
    role: Role,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .aria_selected(on)
        .px_3()
        .py(px(5.))
        .rounded(px(999.))
        .border_1()
        .border_color(gpui::transparent_black())
        .text_size(px(14.))
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .focus_visible(|s| s.border_color(rgb(colors::FOCUS)))
        .when(on, |s| {
            s.bg(rgb(colors::SURFACE))
                .text_color(rgb(colors::INK))
                .shadow_xs()
        })
        .when(!on, |s| {
            s.text_color(rgb(colors::MUTED))
                .hover(|s| s.text_color(rgb(colors::INK)))
        })
        .child(label)
}

#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Secondary,
}

/// A button: focusable, reachable with Tab and pressed with Enter or Space when enabled, faded and
/// inert when not. The caller adds `on_click` only when it's enabled.
fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    kind: Kind,
    enabled: bool,
) -> Stateful<Div> {
    let label = label.into();
    let button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex_none()
        .px_4()
        .py(px(7.))
        .rounded(px(999.))
        .border_1()
        .text_size(px(14.))
        .child(label);
    let button = match kind {
        Kind::Primary => button
            .bg(rgb(colors::INK))
            .border_color(rgb(colors::INK))
            .text_color(rgb(colors::ON_PRIMARY))
            .font_weight(FontWeight::SEMIBOLD),
        Kind::Secondary => button
            .bg(rgb(colors::SURFACE))
            .border_color(rgb(colors::LINE_STRONG))
            .text_color(rgb(colors::INK)),
    };
    if enabled {
        button
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |s| match kind {
                Kind::Primary => s.bg(rgb(colors::PRIMARY_HOVER)),
                Kind::Secondary => s.bg(rgb(colors::HOVER)),
            })
            .focus_visible(|s| s.border_color(rgb(colors::FOCUS)).shadow_sm())
    } else {
        button.opacity(0.38)
    }
}

fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("epub-2-eleven").items([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Quit epub-2-eleven", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open…", OpenBook),
            MenuItem::action("Export EPUB", ExportBook),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("View").items([
            MenuItem::action("Chapter", ShowChapter),
            MenuItem::action("What the Voice Reads", ShowVoice),
            MenuItem::separator(),
            MenuItem::action("Narration", UseNarration),
            MenuItem::action("Conservative", UseConservative),
        ]),
        Menu::new("Chapter").items([
            MenuItem::action("Next Chapter", NextChapter),
            MenuItem::action("Previous Chapter", PrevChapter),
            MenuItem::action("Include or Leave Out", ToggleChapter),
        ]),
    ]);
}

/// A path macOS asked the app to open: a book dropped on the Dock icon, double-clicked in Finder,
/// or chosen with Open With. Anything that isn't a local file is ignored.
fn path_from_url(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file://")?;
    let path = PathBuf::from(epubclean::text::unquote(path));
    path.is_file().then_some(path)
}

fn main() {
    // Finder hands books over as file:// URLs, at launch or later; they wait in this channel until
    // the window can take them.
    let (opened, mut to_open) = futures::channel::mpsc::unbounded::<PathBuf>();
    let app = application();
    app.on_open_urls(move |urls| {
        for path in urls.iter().filter_map(|url| path_from_url(url)) {
            opened.unbounded_send(path).ok();
        }
    });
    app.run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-o", OpenBook, None),
            KeyBinding::new("cmd-e", ExportBook, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-1", ShowChapter, None),
            KeyBinding::new("cmd-2", ShowVoice, None),
            KeyBinding::new("cmd-shift-n", UseNarration, None),
            KeyBinding::new("cmd-shift-c", UseConservative, None),
            KeyBinding::new("cmd-down", NextChapter, None),
            KeyBinding::new("cmd-up", PrevChapter, None),
            KeyBinding::new("cmd-t", ToggleChapter, None),
            KeyBinding::new("tab", FocusNext, None),
            KeyBinding::new("shift-tab", FocusPrev, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        set_menus(cx);

        // One window: closing it quits.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1240.), px(840.)), cx);
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("epub-2-eleven".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(760.), px(520.))),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let mut view = BookWindow::new(window, cx);
                    // `epub-2-eleven book.epub` starts with that book open; anything that isn't an
                    // existing file, like the -psn_ argument older macOS versions pass, is ignored.
                    if let Some(path) = std::env::args_os()
                        .nth(1)
                        .and_then(|arg| std::fs::canonicalize(arg).ok())
                        .filter(|path| path.is_file())
                    {
                        view.open(path, cx);
                    }
                    view
                })
            },
        );
        cx.activate(true);

        cx.spawn(async move |cx| {
            use futures::StreamExt;
            let Ok(window) = window.await else { return };
            while let Some(path) = to_open.next().await {
                window
                    .update(cx, |view, window, cx| {
                        window.activate_window();
                        view.open(path, cx);
                    })
                    .ok();
            }
        })
        .detach();
    });
}
