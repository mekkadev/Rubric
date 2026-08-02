# Rubric — Design System

A macOS reading application. This document is the source of truth for every
visual decision. If a screen contradicts this file, the screen is wrong.

Anti-slop discipline informed by
[awesome-claude-design](https://github.com/rohitg00/awesome-claude-design)
(`prompts/break-default-aesthetic.md`) and Anthropic's frontend aesthetics
cookbook.

---

## 1. Governing idea

**The interface is the apparatus of a book, not the shell of an app.**

Printed books solved reading navigation centuries ago: running heads, folios,
asymmetric margins, marginalia, colophon, index. We do not draw an application
on top of the text. We complete the page.

Every component must trace back to a printed antecedent. A component with no
antecedent is a component we do not need.

| App convention | What we build instead | Antecedent |
| --- | --- | --- |
| Cover grid of cards | Typeset index, rules between entries | Publisher's catalogue |
| Sidebar file tree | Contents, set as a book's contents page | Contents page |
| Notes panel / drawer | Marginalia in the outer margin | Annotated codex |
| Settings dialog | A sheet laid on the page | Tipped-in plate |
| Single scrolling column | A spread: two pages and a gutter | An open book |
| Progress bar | Folio + hairline rule | Page number |
| Toast notifications | Nothing. The page just changes. | — |

---

## 2. Character

Quiet, dense, confident. Closer to a well-set hardback than to a productivity
tool.

The first version of this document said the chrome should disappear entirely.
That was tested and it failed: a reader who cannot see the way to the contents,
the settings or the next page concludes the application has none. Revised, and
the revision is the rule now — **the apparatus of a book is visible, because in
a book it always is.** A codex shows you its contents page, its running heads,
its folios, its ribbon and its margins at every moment. It hides nothing and it
is not cluttered. That, not asceticism, is the standard.

What disappears is only what a book does not have: nothing pulses, nothing
floats, nothing announces itself.

Bold direction over hedged minimalism: this is not "clean and minimal," it is
*typographic*. Hairline rules, real optical alignment, and a single saturated
colour with a job to do.

---

## 3. Colour

Three themes. Each is a paper stock, not a "mode".

### Paper (day)

```
--paper        #FBF9F4   page field
--surface      #F2EEE5   sunken areas (index rows on hover, colophon)
--ink          #1A1815   body text, headings
--ink-muted    #6E6558   folios, running heads, metadata
--rule         #DDD7C9   hairlines, 1px (0.5px on retina where supported)
--rubric       #CC3311   READER MARKS ONLY
```

### Dusk (low light)

```
--paper        #E8E3D8
--surface      #DED8CB
--ink          #211F1A
--ink-muted    #6A6255
--rule         #C9C2B2
--rubric       #B8330F
```

### Night

```
--paper        #191713
--surface      #221F1A
--ink          #E9E3D7
--ink-muted    #948B7D
--rule         #332F28
--rubric       #E8654A
```

### Marker inks

A scribe kept more than one ink. The reader may mark in four, and they are the
four a rubricator actually had — named for the pigment, not for a hex code:

```
--ink-rubric    the vermilion above, and the default
--ink-ochre     #B8860B light / #D9A441 dark
--ink-verdigris #2F6B4F light / #4E9B77 dark
--ink-azure     #2A4B8D light / #5B84D6 dark
```

They exist so a reader can separate an argument from a fact from a doubt, which
is what people actually use colours for. They are applied as a wash behind the
text at the same low opacity, never as text colour, and the interface itself
still uses none of them.

### The rubric rule

`--rubric` is the only saturated colour the *interface* may reach for. It marks **the reader's
own traces and nothing else**: highlights, the current reading position, the
bookmark, the note anchor in the margin.

It is forbidden on: buttons, links, focus rings, hover states, icons, headings,
charts, empty states, decorative rules, and anything the reader did not
personally create. If a red element on screen is not a trace of the reader, it
is a bug.

Selection and focus use `--ink` at reduced opacity, or an inverted block —
never the accent.

`#CC3311` is drawn from Paul Tol's colourblind-safe palette; it holds contrast
against both paper and night stocks.

---

## 4. Typography

**One family for the entire product, interface included.** A book contains no
sans-serif, so neither does this.

- **Literata** (SIL OFL, variable, `opsz` 7–72, `wght` 200–900, true italics)
- Fallback chain: `Literata, "Iowan Old Style", Charter, Georgia, ui-serif, serif`

Newsreader was the first choice and was rejected on inspection: it carries no
Cyrillic. A reader that cannot set a Russian book is not a reader. Every face
here is checked for Latin, Latin Extended, Cyrillic and Cyrillic Extended before
it is considered.

The reader may change the **reading** face — Literata, EB Garamond or Vollkorn,
all three with full Cyrillic — as Apple Books offers Iowan or Charter. The
**interface** face never changes: page furniture is Literata always, so the
chrome keeps one voice while the prose is the reader's to set.

Fonts ship as subsetted `woff2` (latin, latin-ext, cyrillic, cyrillic-ext —
24 faces, ~1.2 MB) and load from disk. The application never contacts a font
CDN; it must work with the network off.

Banned outright: Inter, Roboto, Arial, Helvetica, SF Pro, system-ui, and any
geometric sans as an "interface font". Not because they are bad faces — because
they are the default answer.

### Roles

| Role | Size / leading | Weight | Tracking | Notes |
| --- | --- | --- | --- | --- |
| Body (reading) | 19px / 31px | 400 | 0 | `opsz: auto`, reader-adjustable 16–24px |
| Chapter title | 34px / 42px | 300 | −0.01em | `opsz` high; set on its own page |
| Index entry — title | 17px / 28px | 500 | 0 | |
| Index entry — author | 17px / 28px | 400 italic | 0 | |
| Running head | 11px / 14px | 500 | 0.11em | Uppercase, `--ink-muted` |
| Folio | 12px / 14px | 400 | 0.04em | Tabular figures (`tnum`) |
| Marginalia | 13px / 20px | 400 | 0 | |

### Rules

- Measure: **62–70 characters.** The column width is derived from the measure,
  never from the window width.
- `hyphens: auto` with `lang` taken from the EPUB's OPF metadata — never
  hardcoded to English.
- `text-wrap: pretty` on all prose. `text-wrap: balance` on titles only.
- `hanging-punctuation: first last` — WKWebView supports it; use it.
- `font-variant-numeric: tabular-nums` on every folio, percentage, and duration
  so numbers never shimmer as they change.
- Small caps: use the real `smcp` feature where the face provides it. If it does
  not, use tracked uppercase at reduced size. **Never** synthesise small caps by
  scaling capitals.
- No text is centred except the chapter title and the colophon.

---

## 5. Page canon and grid

Vertical rhythm is a **baseline grid of 15.5px** — half the body leading. Every
vertical dimension in the product is a multiple of it. There is no 4px/8px
spacing scale; the type sets the rhythm.

The reading page uses asymmetric margins after the Van de Graaf canon: the inner
margin is narrow, the outer margin is wide and load-bearing — it holds the
marginalia.

```
┌──────────────────────────────────────────────┐
│                    running head          §   │  ← 3 baselines from top
│                                              │
│   ┌────────────────────────┐   ┌──────────┐  │
│   │                        │   │ marginal │  │
│   │   text column          │   │ note     │  │
│   │   62–70ch              │   │          │  │
│   │                        │   └──────────┘  │
│   └────────────────────────┘                 │
│   inner 1fr              outer 1.618fr       │
│                                              │
│                              ─────────  147  │  ← folio, baseline-aligned
└──────────────────────────────────────────────┘
```

When the window is too narrow for the outer margin, marginalia collapse to
numbered reference marks in the text; they do not become a sidebar or a modal.

---

## 5b. The spread and the contents

A book open on a desk is two pages, not one. Above a threshold width the
reading view sets a **spread**: two columns, each with its own folio, divided
by a **gutter** — and the gutter is real, not a gap. Inner margins are narrower
than outer ones, so the type crowds the binding exactly as it does in print,
and a hairline marks the fold. Below the threshold it is a single page. A turn
moves two pages at once.

The **contents** stand permanently along the leading edge: the cover, the title,
the author, then the chapters, each with its folio and a leader of dots, the
chapter in hand marked with the rubric. It is a contents page, so it is set in
the reading face at index size — not a file tree, not a list of rows with
disclosure arrows. It can be put away; it is shown by default, because a book's
contents are not a secret.

---

## 6. Surfaces

- **No cards.** Nothing is a rounded rectangle with padding and a shadow.
- **Sheets, not dialogs.** A panel that covers part of the page — settings, the
  palette, a note — is a sheet of the same paper laid on top: opaque, square
  cornered, one hairline at its edge, no shadow, no blur, no translucency. It
  is on the page, not floating above it.
- **No shadows.** Separation is achieved with hairline rules and whitespace.
  The single exception is the book cover, which casts a real object shadow
  because it is a real object.
- **Container nesting depth: 2 maximum.** Page → region. That is all.
- Corner radius: `0` on every surface — the window itself is handled by macOS,
  cover images take `2px` like a trimmed board, and controls take `3px` under
  §6b, which is the only other exception.
- Borders: `1px solid var(--rule)`. Never two adjacent borders; collapse them.

### Native shell

The macOS host is used for physics and framing, not for visual language:
transparent titlebar with native traffic lights, native menu bar, native
scroll rubber-banding, trackpad gestures. No vibrancy, no translucency, no
`backdrop-filter` — paper is opaque.

---

## 6b. Controls

The first three versions of this document had no control vocabulary at all:
every action was a word in ink, and a word in ink looks exactly like prose. It
was tested and rejected — a reader could not tell what was pressable, which is
a failure of the interface and not of the reader. Restraint stops at the point
where it costs comprehension.

So Rubric now has real controls. They keep the type and the paper; they gain
the one thing a control must have, which is a boundary that says *this is an
object you can press*.

| Role | Ground | Border | Type |
| --- | --- | --- | --- |
| **Primary** — the action a screen exists for | `--ink` | none | `--paper` |
| **Secondary** — a real action, not the main one | none | 1px `--ink` | `--ink` |
| **Quiet** — an action inside a row of a list | none | 1px `--rule` | `--ink-muted` |
| **Field** — anything typed into | `--surface` | 1px `--rule` | `--ink` |

Binding rules:

- **Radius is 3px on controls and 0 everywhere else.** Surfaces stay square;
  a control is a thing you press and reads as one. This is the single
  exception to §6, and it exists for the same reason this section does.
- **Nothing pressable is smaller than 2.5 baselines high**, with at least one
  baseline of padding on each side. A word with no box around it is not a
  control and never was.
- **Every control shows four states**: rest, hover, pressed, focused. Hover
  fills with `--surface` or deepens the ink; pressed moves down one pixel;
  focus draws a 2px `--ink` ring at 2px offset. A control with only a rest
  state is unfinished.
- **A toggle looks like a toggle**: a capsule with a knob, filled with `--ink`
  when on and bordered when off, with its state also said in words beside it.
  The word alone, in ink against muted ink, is what we had, and it did not read.
- **A choice among several** sets the chosen one as a filled chip and the rest
  as outlined ones. Not ink versus muted type.
- **A row that leads somewhere** fills with `--surface` under the pointer for
  its whole width, so it is visibly one target.
- Labels stay words, never glyphs. §9 still holds: the boundary is what was
  missing, not the icon.

---

## 7. Motion

Three animations exist in the product. Adding a fourth requires deleting one.

| Name | Trigger | Spec |
| --- | --- | --- |
| **Turn** | Page forward/back | Column `translateX`, spring `stiffness 320, damping 34`. No fade, no curl, no shadow sweep. |
| **Open** | Index entry → reading view | Cover expands to the page as a shared element, spring `stiffness 210, damping 30`. |
| **Restock** | Theme change | 180ms cross-fade of `--paper` and `--ink` only. Text does not move. |

Forbidden: scroll-triggered reveals, staggered list entrances, hover lifts,
pulsing or blinking anything, skeleton shimmer, animated gradients, spinners
longer than the work they describe.

`prefers-reduced-motion: reduce` replaces Turn and Open with an instant cut and
disables Restock.

---

## 8. Language

Microcopy is set in the same register as the book: plain, specific, unhurried.

- Say `Nothing here yet. Drop an EPUB anywhere on this page.`
- Not `Welcome to your library! 🎉 Get started by adding your first book.`
- Never: "Welcome to…", "Built for…", "Powered by…", "Seamless", "Effortless",
  "Supercharge", "Get started in seconds", em-dash-joined marketing triplets.
- No emoji anywhere in the product UI.
- Durations are honest and human: `about 12 minutes left in this chapter`.

---

## 9. Iconography

There are no icons.

Actions are words. Structural marks use typographic characters already present
in the family: `¶` `§` `❦` `†` `*`. If a future control genuinely cannot be
expressed in words, it gets a mark drawn to the stroke weight of the type at
that size — not pulled from an icon library. Mixing icon families is an
automatic reject.

---

## 10. Verification checklist

Run against every screen before it is considered done. Any `yes` is a defect.

1. Is there a teal, purple, or gradient anywhere?
2. Is `--rubric` used on anything the reader did not personally create?
3. Does any element blink, pulse, or animate to signal "live"?
4. Is any container nested more than two levels deep?
5. Is a sans-serif or system font rendering anywhere on screen?
6. Are there three equal columns of anything?
7. Is there a coloured rule down the left edge of a block?
8. Are icons from a general-purpose icon set present?
9. Does any animation exist that does not correspond to a physical action?
10. Does any string begin with "Welcome" or contain a marketing adjective?
11. Is a box shadow used on anything that is not a book cover?
12. Do numbers shift horizontally when they change?
13. Is any panel translucent, blurred, rounded, or drawn as a floating card?
13a. Is anything pressable drawn without a boundary, or shorter than 2.5
     baselines, or missing its hover, pressed or focused state?
14. Is a marker ink used for anything the reader did not choose it for?
15. Does the spread lack a real gutter — two columns merely side by side?

---

## 11. Rejected alternatives

Recorded so they are not re-proposed:

- **macOS-native visual language** (SF Pro, vibrant sidebar, rounded cards).
  Correct-looking and completely generic; it is the default answer to
  "beautiful Mac app".
- **Kindle sepia.** `#F4ECD8` with a grey chrome reads as a 2011 e-reader.
- **Cinematic dark with a glowing accent.** Wrong register for long-form
  reading; fatiguing at book length.
- **Cover-forward grid library.** Handsome for twelve books, unusable at two
  hundred, and identical to every media app ever shipped.
- **The chrome that disappears entirely.** Built, shipped, and rejected in use:
  with no visible contents, settings or page affordance, the application read
  as unfinished, and every feature behind a keyboard shortcut counted as
  missing. Restraint is not the same as hiding.
- **Actions as bare words.** Held for three versions on the grounds that a
  boundary is chrome. It is not: it is the only thing that says a word can be
  pressed. Words stay; the boxes came back.
- **Icon toolbars over the page.** The obvious way to make the apparatus
  visible, and the reason every reader looks alike. Rubric names its actions in
  words; a word is unambiguous, translatable, and searchable, and no one has to
  learn what a particular glyph meant to a particular designer.
