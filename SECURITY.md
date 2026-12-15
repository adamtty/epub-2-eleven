# Security policy

## Reporting a vulnerability

Please report security issues **privately** through GitHub:
[**Report a vulnerability**](https://github.com/adamtty/epub-2-eleven/security/advisories/new).
Don't open a public issue for them.

Include what you found, how to reproduce it, and what an attacker could do with it. You'll get a
reply within a week. Once it's fixed, you'll be credited in the advisory unless you'd rather not be.

## Supported versions

Only the latest commit on `main` is supported; there are no release branches.

## Scope

In scope: the cleaner (`core/`), the app (`app/`) and the build scripts (`scripts/`). Especially
interesting: an EPUB that can make the app do anything beyond showing its text, read or write files
outside what you chose, hang it or exhaust memory beyond the documented caps, or get past the XML
hardening. See [Security](README.md#security) for the protections already in place.

Out of scope: vulnerabilities in third-party crates themselves (report those upstream), ElevenLabs,
and attacks that need someone who can already run code as your user.
