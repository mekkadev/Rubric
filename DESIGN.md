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
| Sidebar navigation | Running head + folio | Book page furniture |
| Notes panel / drawer | Marginalia in the outer margin | Annotated codex |
| Settings dialog | Colophon | Colophon |
| Progress bar | Folio + hairline rule | Page number |
| Toast notifications | Nothing. The page just changes. | — |

---

## 2. Character

Quiet, dense, confident. Closer to a well-set hardback than to a productivity
tool. The chrome is willing to disappear entirely — during reading, the only
things on screen are the text, the folio, and the reader's own marks.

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

### The rubric rule

`--rubric` is the only saturated colour in the product. It marks **the reader's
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

## 6. Surfaces

- **No cards.** Nothing is a rounded rectangle with padding and a shadow.
- **No shadows.** Separation is achieved with hairline rules and whitespace.
  The single exception is the book cover on hover, which casts a real object
  shadow because it is a real object.
- **Container nesting depth: 2 maximum.** Page → region. That is all.
- Corner radius: `0` everywhere, except the application window itself (handled
  by macOS) and cover images (`2px`, matching a trimmed board).
- Borders: `1px solid var(--rule)`. Never two adjacent borders; collapse them.

### Native shell

The macOS host is used for physics and framing, not for visual language:
transparent titlebar with native traffic lights, native menu bar, native
scroll rubber-banding, trackpad gestures. No vibrancy, no translucency, no
`backdrop-filter` — paper is opaque.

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
