# Rubric

A macOS reading application typeset like a book, not built like an app.

Rubric opens books and gets out of the way. There is no sidebar, no toolbar and
no icon set. The page carries its own furniture — a running head, a folio, a
wide outer margin where your notes live — because printed books solved reading
navigation several centuries before software tried.

The name comes from rubrication: in manuscripts, the scribe's marks were made
in red. The same rule holds here. The text is ink; a single vermilion is
reserved for your traces alone — highlights, bookmarks, where you stopped
reading. It appears nowhere else in the product.

Read [`DESIGN.md`](DESIGN.md) before writing any interface code. It is
prescriptive on purpose, including about what must never appear on screen.

## Reading

Paste an address and Rubric fetches the book. A direct file link works; so does
a Project Gutenberg or Standard Ebooks landing page, which is followed to the
book it offers. Files can also be dropped onto the window or opened from the
file panel. Format is decided by the bytes, not the extension, so
`download.php?id=41` is read correctly.

| Format | Support |
| --- | --- |
| EPUB 2 / 3 | Metadata, spine, nav or NCX contents, images, covers |
| FictionBook (`.fb2`, `.fb2.zip`) | Nested sections, poetry, epigraphs, embedded images; windows-1251 and koi8-r decoded correctly |
| Mobipocket (`.mobi`, `.prc`) | PalmDOC compression, EXTH metadata, images, `filepos` links |
| Kindle KF8 (`.azw3`) | Partial — see Limits |
| PDF | Text layer only; Rubric reflows prose and does not render fixed pages |
| Plain text | Encoding detected, Gutenberg boilerplate trimmed, chapters inferred |
| HTML, Markdown | Article body extracted, split on headings |

DRM-protected files are refused with an explanation rather than a parse error.

The library is a single SQLite file — `~/Library/Application Support/Rubric/
library.sqlite` — holding every book, mark and position, so it can be copied to
another machine or deleted in one gesture. Importing the same book twice is a
no-op: a reimport never costs you your progress.

## Building

Rubric is a Tauri v2 application: a Rust engine, a WebKit interface, no
Electron. macOS only.

```sh
npm install
npm run tauri icon path/to/icon.png   # required once, before the first build
npm run tauri dev
```

`npm run tauri build` produces the `.app`.

The engine is a plain Rust library with no Tauri dependency, so it builds and
tests anywhere:

```sh
cargo test -p rubric-core
```

The interface also runs in an ordinary browser against fixture data, which is
how it is developed and reviewed without a Mac:

```sh
npm run dev
```

## Releasing

`.dmg` on a Mac, in one command:

```sh
npm run tauri build
```

It lands in `target/release/bundle/dmg/` — at the repository root, since this
is a Cargo workspace, not under `src-tauri/`. For a build that runs on both
Apple Silicon and Intel:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```

Or let CI do it. `.github/workflows/release.yml` builds the universal binary on
a macOS runner and attaches the `.dmg` to a **draft** release:

```sh
npm version patch          # or minor, major — writes package.json and tags
git push --follow-tags
```

The draft waits in the repository's Releases tab until you publish it. The
same workflow can be run from the Actions tab without a tag, which builds and
uploads the `.dmg` as a run artifact and publishes nothing — the cheap way to
find out whether the build is healthy.

### Signing

The workflow does not sign. Wiring the `APPLE_*` variables to secrets that do
not exist breaks the build rather than skipping the step: GitHub substitutes an
absent secret with an empty string, the variable counts as set, and the bundler
tries to import a certificate from nothing. The variables are therefore
commented out in `release.yml`, with the list of what to restore.

Signing needs `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID` as
repository secrets, which means enrolling in the Apple Developer Program.

Until then the result is an unsigned `.dmg`
that Gatekeeper refuses on first open — "Rubric is damaged and can't be
opened" is the message it chooses, and it is not true. To open it anyway:

```sh
xattr -dr com.apple.quarantine /Applications/Rubric.app
```

Right-click → Open works too, for one machine at a time.

## Layout

```
core/          the engine: detection, parsers, sanitising, fetching, library
src-tauri/     the desktop shell; thin, and holds no logic of its own
src/           the interface
  styles/tokens.css   the design system, in one file
DESIGN.md      the design system, in prose
```

## Limits

Known and deliberate, rather than discovered later:

- **KF8/AZW3 is partial.** SKEL and fragment indices are not reassembled, and
  cross-part links are dropped. MOBI 6 is complete.
- **HUFF/CDIC-compressed Mobipockets are unsupported** — common in older
  commercial files. They fail with a clear message rather than garbage.
- **Neither MOBI parser has met a file from `kindlegen`.** Both are tested
  against PalmDB containers built byte by byte in the tests.
- **Scanned PDFs are refused.** With no text layer there is nothing to reflow;
  Rubric says so instead of adding an empty book. PDF titles fall back to the
  filename, as the Info dictionary is not read.
- **`download()` has no live network test.** Redirects, the size cap and page
  following are covered only by unit tests over recorded shapes.
- **The interface has no DOM test suite.** Pagination, the page turn and the
  mark round-trip were verified by rendering and reading, not by assertion.
- **Inline SVG illustrations and MathML are dropped** by the sanitiser.

## Licence

MIT.
