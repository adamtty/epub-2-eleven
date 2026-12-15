<div align="center">

# epub-2-eleven

**Strip the furniture from an EPUB so ElevenLabs reads the book, and nothing else.**

[![CI](https://github.com/adamtty/epub-2-eleven/actions/workflows/ci.yml/badge.svg)](https://github.com/adamtty/epub-2-eleven/actions/workflows/ci.yml)
[![CodeQL](https://github.com/adamtty/epub-2-eleven/actions/workflows/codeql.yml/badge.svg)](https://github.com/adamtty/epub-2-eleven/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/adamtty/epub-2-eleven/badge)](https://scorecard.dev/viewer/?uri=github.com/adamtty/epub-2-eleven)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

</div>

ElevenLabs turns an EPUB into an audiobook by reading out every word in it. That includes the
copyright page, the table of contents, "47" at the bottom of every page, the running head at the top,
and the little "1" after a sentence that points at a footnote. You pay per character for all of it.

epub-2-eleven is a small native Mac app. Open a book and it works out which parts are the book and
which are furniture, and shows you the result before you commit: struck-out lines are cut, and one
click puts any of them back. Then it writes a clean EPUB 3 holding just the text the voice should
read, ready for ElevenReader or ElevenLabs. The cover image and the title metadata stay, so the book
still looks right in your library.

![A chapter open in epub-2-eleven: running heads and page numbers are struck out, the chapter list on the left shows the front matter left out](docs/chapter.png)

## What it cuts

There are two presets. You can override any chapter or line with a click.

| | **Narration** (default) | **Conservative** |
|---|---|---|
| Cover, title page, copyright, contents, colophon | cut | cut |
| Dedication, preface, foreword, introduction, acknowledgements, afterword | cut | kept |
| "Also by", about the author, index, glossary, bibliography, notes | cut | kept |
| Prologue and epilogue | kept | kept |
| Page numbers, running heads and footers, page breaks | cut | cut |
| Citation marks (`¹`, `[12]`, `”13`) | cut | cut |
| Footnotes, note references, captions, image descriptions | cut | kept |

It also tidies the text the voice reads:

- **Drop caps.** `<span class="dropcap">T</span>he night` is read as "The night", not "T he night".
- **Hyphens.** Soft hyphens are removed and words split across a line break are rejoined, while
  real hyphens like "Jean-Luc" stay.
- **Images.** A picture is replaced by its description, or left out entirely in Narration.

Chapters are recognised from the book's own markup where it has any (`epub:type`, landmarks, the
EPUB 2 guide), then from headings and filenames. Running heads and page numbers are found by what
repeats from chapter to chapter.

The **What the voice reads** tab shows the exact text that will be exported, with a live character
count, so you know what ElevenLabs will bill before you upload. ⌘1 and ⌘2 switch between the tabs, and
⌘↑/⌘↓ move between chapters.

![The "What the voice reads" tab: plain paragraphs of the chapter, no page numbers or headers](docs/voice.png)

## Install

epub-2-eleven is a macOS app for Apple silicon (macOS 11 or newer).

1. Download `epub-2-eleven-<version>-macos-arm64.zip` from the
   [latest release](https://github.com/adamtty/epub-2-eleven/releases/latest) and unzip it.
2. Move `epub-2-eleven.app` to Applications.
3. The app isn't signed with an Apple Developer ID, so macOS blocks it the first time. Try to open
   it, then go to **System Settings → Privacy & Security**, scroll down and click **Open Anyway**
   (once). Or, in Terminal: `xattr -dr com.apple.quarantine /Applications/epub-2-eleven.app`.

To check a download, use the `SHA256SUMS` file and the build attestation attached to the release:

```bash
shasum -a 256 -c SHA256SUMS --ignore-missing
gh attestation verify epub-2-eleven-<version>-macos-arm64.zip --repo adamtty/epub-2-eleven
```

The second command checks the zip was built from this repository by its release workflow.

### Build from source

You need [Rust](https://rustup.rs) and the Xcode command line tools (`xcode-select --install`).

```bash
git clone https://github.com/adamtty/epub-2-eleven && cd epub-2-eleven
scripts/build-app.sh
cp -R target/release/bundle/macos/epub-2-eleven.app /Applications/
```

### Using it

Open a book: click **Open** (⌘O), drop an EPUB on the window, or use **Open With** on an EPUB
in Finder. Check the chapters and lines, then click **Export EPUB** (⌘E). The cleaned copy is
written next to the original as `<name>-elevenlabs.epub`.

To try it without a book of your own, the demo book is the opening of *Pride and Prejudice*, with
made-up furniture:

```bash
cargo run -p epub-2-eleven-core --example demo_book -- demo.epub
```

### What it won't do

- **DRM.** A book with `META-INF/encryption.xml` is refused. epub-2-eleven only works on files you
  can already open, and it doesn't remove DRM.
- **Fixed-layout books** (comics, picture books, `rendition:layout` set to `pre-paginated`) are
  refused, because there the page furniture *is* the page.

## Security

epub-2-eleven runs entirely on your machine and makes no network requests. A book is untrusted
input, so it's handled like one:

- **Nothing in a book runs.** The preview is drawn by the app itself as plain styled text, not in a
  web view, so scripts, links, images, styles, SVG, forms and event handlers in a book never do
  anything.
- **Safe XML parsing.** Entities are never expanded, and a DOCTYPE can't pull in anything, so XXE
  and "billion laughs" files don't work. Malformed chapters fall back to an HTML parser.
- **No zip bombs.** Each file inside the EPUB is capped at 64 MB unpacked and the whole book at
  512 MB, whatever the zip headers claim. The markup is capped at 50,000 nodes a chapter and
  200,000 a book, and every walk of it is iterative, so deep nesting can't overflow the stack.
- **Safe writes.** Exports are written to a temp file and renamed into place, so an existing
  symlink is replaced rather than written through, and a failed export leaves nothing behind.
- **Fuzzed.** The chapter and package parsers are fuzzed with
  [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) in CI. Earlier fuzzing found and fixed
  three crashes, which are kept in `fuzz/corpus/` as regression cases.

Found something? Please see [SECURITY.md](SECURITY.md) and report it privately.

## Development

```bash
cargo test --workspace            # cleaning and hostile-file tests
cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check
cargo run -p epub-2-eleven -- demo.epub   # the app, opening a book
```

The fuzzers need nightly Rust and `cargo install cargo-fuzz`:

```bash
cd fuzz
cargo +nightly fuzz run chapter corpus/chapter -- -max_total_time=60
cargo +nightly fuzz run package corpus/package -- -max_total_time=60
```

| Path | What's in it |
|---|---|
| `core/src/epub.rs` | reads the EPUB: container, package, spine, navigation, cover |
| `core/src/classify.rs` | decides each chapter's role and marks furniture inside chapters |
| `core/src/render.rs` | the spoken text and the preview, from the same cuts |
| `core/src/export.rs` | writes the clean EPUB 3 |
| `core/src/markup.rs`, `tree.rs` | the hardened XML/HTML parsing and the document tree |
| `app/src/main.rs` | the window |
| `scripts/build-app.sh` | builds and signs the app bundle |
| `scripts/sign-release.sh` | signs with a Developer ID and notarises (the release workflow) |
| `scripts/verify-release.sh` | rebuilds a release and checks it matches |

## Reproducible builds

Every release can be rebuilt from its tag and checked byte for byte. `BUILDINFO`, attached to each
release, records the commit, Xcode, macOS SDK and Rust versions it was built with. On an Apple
silicon Mac with that Xcode selected:

```bash
scripts/verify-release.sh v0.2.0
```

This downloads the release, checks its checksum and build attestation, rebuilds the app from the
tag's source and compares every file. Code signatures can't be reproduced (they record the signing
tool and, for a Developer ID, a certificate and time), so executables are compared without them and
the signature files are skipped. Everything else has to match. CI builds the app twice in different
folders every week to catch anything that would break this.

## Releasing

1. Bump `version` in `Cargo.toml` (and the lockfile: `cargo update -w`), merge it.
2. Push a signed tag: `git tag -s v0.2.0 -m "epub-2-eleven 0.2.0" && git push origin v0.2.0`.

The release workflow checks the tag matches `Cargo.toml`, builds the app, and publishes the zip
with `SHA256SUMS`, `BUILDINFO`, the build attestation and the license files. Builds are ad-hoc
signed unless the `release` environment has the Apple secrets (`APPLE_CERTIFICATE`,
`APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_API_ISSUER`, `APPLE_API_KEY`,
`APPLE_API_KEY_P8`), in which case it's signed with the Developer ID and notarised.

## Uninstall

Drag `epub-2-eleven.app` from Applications to the Bin. It keeps no settings or state; the only
files it ever writes are the `-elevenlabs.epub` copies you export.

## License

[MIT](LICENSE). Third-party licenses are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Not affiliated with ElevenLabs.
