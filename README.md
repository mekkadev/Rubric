# Rubric

A macOS reading application typeset like a book, not built like an app.

Rubric opens EPUBs and gets out of the way. There is no sidebar, no toolbar, no
icon set. The page carries its own furniture — a running head, a folio, a wide
outer margin where your notes live — because printed books solved reading
navigation several centuries before software tried.

The name comes from rubrication: in manuscripts, the scribe's marks were made in
red. Here the same rule holds. The text is ink; a single vermilion is reserved
for your traces alone — highlights, bookmarks, where you stopped reading. It
appears nowhere else in the product.

## Status

Early. The design system is settled; the application is not yet built.

- [x] [`DESIGN.md`](DESIGN.md) — visual system, page canon, motion, verification checklist
- [ ] EPUB parsing and library storage
- [ ] The reading page
- [ ] Typography controls
- [ ] Highlights and marginalia
- [ ] Search and table of contents

## Planned stack

- **Tauri v2** — native window, menus, trackpad gestures; a ~10 MB binary
- **Rust** — EPUB unpacking, OPF/spine parsing, SQLite for position and notes
- **React + TypeScript + Vite** — the page itself
- **CSS multi-column** for pagination, so the text reflows honestly at any size
  or measure

## Design

Read [`DESIGN.md`](DESIGN.md) before writing any interface code. It is
prescriptive on purpose, including about what must never appear on screen.
