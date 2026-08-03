# tools/frames.mjs — the page turn, measured

The turn is meant to feel like an object with mass and to be fast on a 120Hz
display. Those are the same requirement: a turn that follows the hand cannot
afford a frame of layout. This is the instrument the requirement is checked
with. Everyone working on the turn runs this one, on this machine, against a
build, so that the numbers can be put next to each other.

## Running it

```sh
npm run build
npx vite preview --port 4173 --strictPort &
node tools/frames.mjs
```

It does not build and it does not serve. It measures the built application, not
a dev server serving unbundled modules through a transform pipeline, and if
nothing answers on 4173 it says so and stops.

The three scenario lines go to **stdout** and nothing else does. Everything
else — progress, metadata, warnings — goes to stderr. So a comparison is:

```sh
node tools/frames.mjs > before.txt      # on the current tree
# ...make the change, npm run build, restart the preview server...
node tools/frames.mjs > after.txt
diff before.txt after.txt
```

The raw numbers — every frame interval, every long-animation-frame entry, the
full breakdown of layout reads — are written to `tools/frames.json`.

Flags, all of which are for iteration and none of which belong in a claim:
`--port=4173`, `--only=keys,flick,drag`, `--repeat=3`, `--out=<path>`,
`--headed`.

## The three scenarios

Each runs three times, in a fresh browser context, starting from page one of
the same book, and the frames of the three runs are pooled. Once is not a
measurement on a four-core VM.

| | what it does | what it is for |
|---|---|---|
| `keys` | 24 turns by ArrowRight, 420ms apart | the turn animation, one after another, with nothing else going on |
| `flick` | 12 trackpad flicks: a burst of 12 horizontal wheel events over ~120ms, 500ms apart | the gesture that commits a turn, and the work that lands between the last event and the animation |
| `drag` | 8 slow pointer drags across the page, 60 moves each over ~600ms | the gesture path itself — every move is a frame the hand is asking to be followed — rather than the animation it ends in |

`drag` reports `the folio did not change` on the current tree. That is correct
and it is the point: there is no drag-to-turn gesture yet, so what the scenario
measures today is what the page costs while a pointer is dragged across it. When
a gesture is added, the warning goes away by itself and the numbers become the
numbers for that gesture.

## The line

```
keys   runs=3 frames=1468 p50= 16.70 p95= 33.40 p99= 50.00 max=  50.10 over16.7= 627/ 42.7% over8.34=1468/100.0% drop= 319/ 21.7% loaf= 11 block=   1.3 long=  61.8 s&l=   0.4 layout=  138 reads= 1326
```

Fixed columns, fixed widths, so two runs diff.

- **runs** — how many runs were pooled. Two lines with different `runs` are not
  comparable; the column is there so that mistake is visible in the diff.
- **frames** — frame intervals recorded, pooled over the runs.
- **p50 / p95 / p99 / max** — the interval between presented frames, in ms.
  Nearest rank on the pooled sample, index `floor(n·q)`, which is the
  convention the round's first baseline was taken with.
- **over16.7 / over8.34** — count and share of intervals past one 60Hz frame
  and one 120Hz frame. Read `over16.7` with care: a healthy 60Hz tick is
  reported as 16.7 or 16.8 by turns, so a flawless run still puts a quarter to
  a half of its frames over the line. It is in the line because it was asked
  for; `drop` is the honest version.
- **drop** — intervals longer than 1.5×p50: a frame the display did not get.
  Self-calibrating, so it means the same thing on a 60Hz VM and a 120Hz panel.
- **loaf** — long-animation-frame entries inside the recorded window.
- **block** — the worst `blockingDuration` of those. Usually 0 here, and that
  is not a bug: `blockingDuration` only counts the part of a task past 50ms, so
  a frame that is long because of a dozen medium pieces of work reports zero.
  With synthesised key events — dispatching `KeyboardEvent` from inside a timer
  — the turn's work lands in one task and this number is large; with real key
  events, which is what this harness sends, it usually does not.
- **long** — the duration of the worst long animation frame. On real input this
  is the number that actually moves.
- **s&l** — how much of that worst frame was style and layout, from the entry's
  `styleAndLayoutStart`. Zero means the engine reported no style-and-layout
  phase in it, i.e. the long frame was not layout.
- **layout** — how many times layout was forced during the recorded window,
  counting the two the rules name: `Element.prototype.getBoundingClientRect`
  and the `offsetWidth` getter. Both are monkey-patched from an init script, so
  the patch is in place before any of the application's own script runs and a
  module that captured the method at import time is still counted. The counter
  is armed only for the window being recorded.
- **reads** — every counted way of asking the engine for a box, added up:
  the two above plus `offsetHeight`, `offsetTop/Left`, `clientWidth/Height`,
  `scrollTop/Height`, `getComputedStyle`, `Element.getClientRects`, and
  `Range.getBoundingClientRect`/`getClientRects`. It is there so that a read
  cannot be moved out of sight by reaching for a different spelling of the same
  thing. `tools/frames.json` breaks it down by name.

The honest target for `layout` and `reads` on the frame path is zero.

## The baseline on this machine

Taken at commit `fe29932`, Chromium 141.0.7390.37, viewport 1512x950 at a 2x
device scale, on the four-core Linux VM this round is being worked on, against
`npm run build` + `vite preview`. `tools/frames.json` holds its raw numbers.

```
keys   runs=3 frames=1609 p50= 16.70 p95= 33.30 p99= 49.90 max=  50.10 over16.7= 607/ 37.7% over8.34=1609/100.0% drop= 191/ 11.9% loaf=  4 block=   0.0 long=  63.1 s&l=   0.6 layout=  138 reads= 1326
flick  runs=3 frames=1006 p50= 16.70 p95= 33.30 p99= 33.40 max=  50.00 over16.7= 280/ 27.8% over8.34=1006/100.0% drop=  80/  8.0% loaf=  1 block=   0.0 long=  53.0 s&l=   0.2 layout=   72 reads=  693
drag   runs=3 frames=1462 p50= 16.70 p95= 16.80 p99= 16.80 max=  50.00 over16.7= 391/ 26.7% over8.34=1462/100.0% drop=   4/  0.3% loaf=  2 block=   0.0 long=  57.3 s&l=   0.0 layout=   45 reads=  110
```

### What the noise floor is

The same command again, immediately, on the same build, nothing changed:

```
keys   runs=3 frames=1569 p50= 16.70 p95= 33.40 p99= 49.90 max=  66.70 over16.7= 582/ 37.1% over8.34=1569/100.0% drop= 229/ 14.6% loaf=  6 block=   0.0 long=  68.6 s&l=   0.4 layout=  138 reads= 1326
flick  runs=3 frames= 977 p50= 16.70 p95= 33.30 p99= 33.40 max=  83.30 over16.7= 307/ 31.4% over8.34= 977/100.0% drop=  99/ 10.1% loaf=  3 block=   0.0 long=  80.0 s&l=   0.3 layout=   72 reads=  693
drag   runs=3 frames=1461 p50= 16.70 p95= 16.80 p99= 16.80 max=  66.70 over16.7= 352/ 24.1% over8.34=1461/100.0% drop=   6/  0.4% loaf=  3 block=   0.0 long=  68.3 s&l=   0.2 layout=   45 reads=  108
```

So, on this machine:

- `layout` and `reads` are **exactly** repeatable: 138 and 1326 for the keys in
  both runs, 72 and 693 for the flick in both, 45 for the drag. They are counts
  of what the code did, not of what the machine felt like doing. A change in
  them is a real change, down to one call. Drive these.
- `p50`, `p95` and `p99` are stable to the reporting precision.
- `drop` moves by nearly three points on the keys (11.9% against 14.6%), and
  earlier runs of this same build reached 21.7%. `loaf` moves between 1 and 6
  on the flick, `long` by 20ms. **A win of that size in `drop`, `loaf` or
  `long` alone is not a win.** Claim those only when they move together with
  `p95`/`p99`, or by much more than this.
- `max` is one sample and proves nothing by itself. The drag's `max` was 50.0
  and 66.7 in these two runs and 283.3 in an earlier one, on a build whose
  drag `p99` has never left 16.80. Quote `max` alongside `p99`, never instead
  of it.

### What the current numbers say

The keys are the loud scenario: a third of the pooled frames are over one
60Hz period and 12–15% are dropped outright, with a worst long frame in the
sixties of milliseconds. The flick is a little quieter and the drag, which
today turns no page, is almost clean — 0.3% dropped — which is what a page
that is only being pointed at should look like.

The number that explains it is on the same line. `reads=1326` over the three
pooled runs is **442 layout reads per 24-turn run — about 18 per page turn**,
and the two the rules name are the small half of it. The pooled breakdown, from
`scenarios.keys.forcedLayoutDetail`:

| | pooled over 3 runs | per turn |
|---|---|---|
| `Range.getBoundingClientRect` / `getClientRects` | 1095 | ~15 |
| `Element.getBoundingClientRect` | 138 | ~2 |
| `getComputedStyle` | 36 | 0.5 |
| `clientWidth` / `clientHeight` | 21 | 0.3 |
| `scrollTop` / `scrollHeight` | 18 | 0.25 |
| `offsetHeight`, `offsetTop`/`Left` | 9 + 9 | 0.25 |
| `offsetWidth` | 0 | 0 |

Fifteen range measurements per turn is the finding. It is invisible if only the
two named accessors are counted, which is why `reads` is on the line beside
`layout`.

### Against the figures the round was given

The owner's baseline was `frames 536, p50 16.70, p95 33.40, p99 50.00, max
50.10, 211/536 over 16.7ms, 6 long frames, worst blocking 155.5ms`, from a
single 24-turn run of the keys. A single `--repeat=1 --only=keys` run of this
harness reproduces it: `frames 509–543, p50 16.70, p95 33.30–33.40, p99 50.00,
max 50.10`. The counts differ where they must — the frames of three runs are
pooled here, and `block` is small because real key events are sent rather than
synthesised ones.

## Two things about the browser it drives

**It rasterises at 2x** (`--force-device-scale-factor=2`), as the round's first
baseline did and as every Mac this product runs on does. This is not a detail.
At 1x, the same 24 turns on this VM present at a flat 60Hz with a `max` of
16.80ms and the turn looks perfect — which is only a statement about how few
pixels it was asked to paint. Measure at 1x and there is nothing to fix.

**It sends input over CDP without waiting for each event.** Playwright's mouse
API awaits every event, and Chromium answers a wheel or a move only once the
renderer has taken it, about 32ms apiece here. Twelve of those is a third of a
second: a burst meant to last 120ms arrives as a slow trickle that the
application's own 140ms gesture timer discards, and the flick turns no page. So
the raw command is sent and settled later, paced by a local clock. Wheel deltas
are divided by the device scale, because Chromium multiplies a dispatched wheel
delta by it while leaving coordinates in CSS pixels — what the page sees is then
the travel intended, in the units the page reasons in.

## Rules

- Never quote a figure from this that you did not take. The line is cheap to
  produce; produce it.
- Compare like with like: same `runs`, same build, same machine, preview server
  restarted after a rebuild.
- `playwright-core` is borrowed from the round's scratchpad and is deliberately
  not a dependency of this project. Point it elsewhere with
  `RUBRIC_PW_ROOT=/path/to/a/dir/with/node_modules`, and the browser with
  `RUBRIC_BROWSERS=/opt/pw-browsers`.
