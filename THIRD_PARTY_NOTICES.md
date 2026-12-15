# Third-party notices

epub-2-eleven is [MIT](LICENSE). The app is built from Rust crates published on crates.io, nearly all under
permissive licenses (MIT, Apache-2.0, BSD, Zlib, ISC, Unicode or similar), except `option-ext`, which is
**MPL-2.0**: its unmodified source is at https://github.com/soc/option-ext and on crates.io. GPUI pulls it in.

The license and notice texts of every crate in the app are collected into `THIRD_PARTY_LICENSES.txt` inside
the app bundle (`epub-2-eleven.app/Contents/Resources/`) by `scripts/third-party-licenses.py` when
`scripts/build-app.sh` builds it.

The demo book (`cargo run -p epub-2-eleven-core --example demo_book`) uses the opening of Jane Austen's
*Pride and Prejudice*, which is in the public domain.
