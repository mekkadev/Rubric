# rubric

<img src="docs/rubric.gif" width="880" alt="">

a reading application for macos, apple silicon. it opens epub, fictionbook,
mobi, kindle, pdf, comics and plain text, and it sets them the way a book is
set: an open spread with a real gutter, contents down the leading edge, notes
in the margin, a ribbon where you stopped.

paste an address and it fetches the book. a direct link works, and so does a
catalogue page — it follows the page to the file. books can also be dropped on
the window or opened from finder.

it will also read a book aloud and hand you back an m4b with chapter marks. the
voice is the system's, a neural model you fetch, or a service you have a key
for. for russian it knows where the stress falls, which is the difference
between a reader and a metronome.

## install

```sh
npm install
npm run tauri icon path/to/icon.png   # once
npm run tauri build
```

the `.dmg` lands in `target/release/bundle/dmg/`. builds are unsigned, so the
first open needs `xattr -dr com.apple.quarantine /Applications/Rubric.app`.

the engine is a plain rust library with no tauri dependency, so it builds and
tests anywhere:

```sh
cargo test -p rubric-core
```

## what it reads

| | |
| --- | --- |
| epub 2 / 3 | metadata, spine, nav or ncx, images, covers |
| fictionbook | nested sections, poetry, epigraphs; windows-1251 and koi8-r decoded |
| mobipocket | palmdoc, exth metadata, images, filepos links |
| kindle kf8 | partial — see limits |
| pdf | text reflowed, or real pages rendered |
| cbz | comics, one page at a time or two |
| txt, html, markdown | encoding detected, gutenberg boilerplate trimmed |

format is decided by the bytes, not the extension, so `download.php?id=41` is
read correctly. drm-protected files are refused with a sentence, not a stack
trace.

## numbers

measured, not estimated.

| | |
| --- | --- |
| engine tests | 456 |
| stress dictionary | 872,742 russian forms, 1.04 mb |
| stress resolved | 95.8% of onegin, 100% of a page of modern prose |
| narration pauses | asked 220 / 640 / 1400 ms, measured within 0.083 ms |
| join discontinuity | 346 of 32,768 — the tone's own step. a butt join would be 11,676 |
| fonts | 24 faces, 1.2 mb, bundled; no cdn |
| library | one sqlite file |

## limits

- kf8 is partial: skel and fragment indices are not reassembled.
- huff/cdic mobipockets are unsupported. they fail with a message.
- neither mobi parser has met a file from kindlegen.
- scanned pdfs render but do not reflow; a pdf's title comes from its filename.
- neural voices need espeak-ng on the machine for anything but russian.
- the interface has no dom test suite.

## stack

rust for the engine, tauri v2 for the shell, react and typescript for the
interface, sqlite for the library, onnx runtime for local voices. literata, eb
garamond and vollkorn, all with cyrillic.

mit.
