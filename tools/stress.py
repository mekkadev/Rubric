#!/usr/bin/env python3
"""Build the Russian stress dictionary the narrator reads from.

Russian stress is lexical and drives vowel reduction, so a synthesiser cannot
get it from the spelling. This builds the lookup table it uses instead.

    python3 tools/stress.py                  # fetch, build, write the blob
    python3 tools/stress.py --from ru.jsonl  # build from a copy already here
    python3 tools/stress.py --keep ru.jsonl  # and save the download for next time

Needs nothing but the standard library. The output is
`core/src/narrate/stress.bin`, which `core/src/narrate/stress.rs` includes with
`include_bytes!`. The blob is committed, so a build does not depend on a
download; rerun only when the source changes.

# Source and licence

The words and their stress marks come from the English Wiktionary, via the
machine-readable extraction `wiktextract` publishes at
<https://kaikki.org/dictionary/Russian/>. Its Russian entries carry the stress
on the headword and on every form of every inflection table, so one lemma
yields its whole paradigm already accented.

Licence: Creative Commons Attribution-ShareAlike and GFDL 1.3, the licence of
all English Wiktionary text. The generated `stress.bin` — that file alone, not
the rest of Rubric — is therefore CC BY-SA, attributed to Wiktionary and its
contributors. `wiktextract` itself is MIT, and is the tool rather than the data.

# What is kept

Only forms carrying an acute accent; a form written without one says nothing
about stress. Beyond that:

* forms tagged obsolete, archaic, dated, dialectal, rare, pre-reform or
  alternative are dropped;
* forms with `ё` are dropped: `ё` is always stressed and the narrator applies
  that rule itself;
* one-syllable words are dropped, for the same reason — there is no choice to
  record;
* anything that is not a single run of Cyrillic letters is dropped: a
  transliteration, a phrase, a hyphenated compound. The narrator reads a
  hyphenated word as two words anyway.

# Homographs

`замок` is two words on the page and one in the file, and so are `мука`,
`потом`, `дома`, `село` and a few thousand others. Each spelling therefore
carries an ordered list of readings, each with the part of speech it belongs
to, and the narrator resolves them in this order:

1. the part of speech, when the words around it settle which one this is —
   a noun after a preposition, a verb after a subject pronoun;
2. otherwise the commoner reading, which is the first in the list.

Wiktionary carries no frequency information, and counting inflected forms
measures paradigm size rather than frequency. So `COMMONER` below is a short
hand-written table covering the homographs common in literary prose, and
everything outside it falls back to attestation count, ties broken towards the
earlier stress.

# The format

A sorted, front-coded table with a block index, deflated. The whole thing is
one megabyte in the binary and about four in memory, and only when a Russian
book is actually narrated without espeak-ng on the machine.

    magic     8  b"RUBSTRS" + format version
    alphabet  1  letters in the alphabet (32)
    block     1  entries per block (32)
    reserved  2  zero
    words     4  u32 le
    blocks    4  u32 le
    body      4  u32 le, length of the body once inflated
    deflated  4  u32 le, length of the body as stored
    offsets   blocks * 4, u32 le, into the inflated body
    payload   the deflated body

Each entry in the body is

    shared    1  bytes this key shares with the one before it in its block
    length    1  low 6 bits: bytes that follow; high 2 bits: readings minus one
    key       length bytes, one per letter, indexed into ALPHABET
    readings  1 byte each: high 3 bits part of speech, low 5 bits vowel index

so a word costs about five bytes, and the first entry of every block repeats
its whole key so that a binary search can land on it without decoding anything
before it.
"""

from __future__ import annotations

import argparse
import collections
import json
import struct
import sys
import urllib.request
import zlib
from pathlib import Path

SOURCE = "https://kaikki.org/dictionary/Russian/kaikki.org-dictionary-Russian.jsonl"

ACUTE = "́"
GRAVE = "̀"
VOWELS = "аеёиоуыэюя"

# The 32 letters, in Unicode order, with ё left out: a word containing ё is not
# stored at all. Byte-wise comparison of these codes is therefore the same
# ordering as comparing the words themselves, which is what lets the Rust side
# binary search the table without decoding it back into text.
ALPHABET = "абвгдежзийклмнопрстуфхцчшщъыьэюя"
CODE = {letter: index for index, letter in enumerate(ALPHABET)}

MAGIC = b"RUBSTRS\x01"
BLOCK = 32
MAX_KEY = 63  # six bits of the length byte
MAX_READINGS = 4  # two bits of the length byte
MAX_VOWELS = 32  # five bits of a reading byte

# Parts of speech, as the narrator can tell them apart from the words around a
# homograph. Anything finer would need a parser, and anything coarser would not
# separate `вести` the verb from `вести` the noun.
ANY, NOUN, VERB, ADJECTIVE, ADVERB = 0, 1, 2, 3, 4

PARTS = {
    "noun": NOUN,
    "name": NOUN,
    "verb": VERB,
    "adj": ADJECTIVE,
    "det": ADJECTIVE,
    "num": ADJECTIVE,
    "adv": ADVERB,
}

# Forms that are in Wiktionary for the record rather than for a reader.
SKIP = {
    "romanization",
    "table-tags",
    "no-table-tags",
    "inflection-template",
    "class",
    "obsolete",
    "archaic",
    "dated",
    "dialectal",
    "rare",
    "pre-reform",
    "alternative",
    "error-unrecognized-form",
}

# Homographs common in a Russian book, and which reading to take when the
# sentence around them does not settle it. The value is the stressed vowel
# counted from zero, the same as everything else in the file. Hand-written, and
# chosen for literary prose; see the note on frequency in the module docstring.
COMMONER = {
    "атлас": 0,  # а́тлас, the book of maps, before the fabric
    "большая": 1,  # больша́я, the size, not the comparative
    "вести": 1,  # вести́, to lead, before the news
    "дома": 0,  # до́ма, at home, before the houses
    "духи": 0,  # ду́хи, spirits, before the perfume
    "замок": 0,  # за́мок, the castle, before the lock
    "мука": 0,  # му́ка, the torment, before the flour
    "пили": 0,  # пи́ли, they drank, before the imperative saw
    "плачу": 0,  # пла́чу, I weep, before I pay
    "потом": 1,  # пото́м, afterwards, before the sweat
    "пропасть": 1,  # пропа́сть, to vanish, before the abyss
    "село": 1,  # село́, the village, before the sun set
    "стоит": 1,  # стои́т, it stands, before it costs
    "уже": 1,  # уже́, already, before narrower
}


def fetch(url: str, into: Path | None) -> Path:
    """Download the extraction, or reuse one that is already here."""
    if into is not None and into.exists() and into.stat().st_size > 0:
        print(f"using {into} ({into.stat().st_size / 1e6:.0f} MB)")
        return into
    destination = into or Path("kaikki-russian.jsonl")
    print(f"fetching {url}")
    with urllib.request.urlopen(url) as response, destination.open("wb") as out:
        read = 0
        while chunk := response.read(1 << 20):
            out.write(chunk)
            read += len(chunk)
            print(f"\r  {read / 1e6:.0f} MB", end="", file=sys.stderr, flush=True)
    print(file=sys.stderr)
    return destination


def accented(form: str) -> tuple[str, int] | None:
    """A form, as the key it is filed under and the vowel it stresses.

    `None` when there is nothing to record: no accent, a letter that is not
    Cyrillic, `ё`, or a single syllable that had no choice anyway.
    """
    word = form.strip().lower().replace(GRAVE, "")
    if ACUTE not in word:
        return None
    bare = word.replace(ACUTE, "")
    if not bare or len(bare) > MAX_KEY or any(letter not in CODE for letter in bare):
        return None
    if len([letter for letter in bare if letter in VOWELS]) < 2:
        return None

    # The last acute wins. A Russian compound may print two, and the later one
    # is the main stress; a word with one is unaffected either way.
    at, seen = None, -1
    for letter in word:
        if letter in VOWELS:
            seen += 1
        elif letter == ACUTE and seen >= 0:
            at = seen
    if at is None or at >= MAX_VOWELS:
        return None
    return bare, at


def read_entries(path: Path) -> dict[str, collections.Counter]:
    """Every accented form in the extraction, filed under its bare spelling."""
    found: dict[str, collections.Counter] = collections.defaultdict(
        collections.Counter
    )
    lines = 0
    with path.open(encoding="utf-8") as source:
        for line in source:
            lines += 1
            try:
                entry = json.loads(line)
            except json.JSONDecodeError:
                continue
            if entry.get("lang_code") != "ru":
                continue
            part = PARTS.get(entry.get("pos"), ANY)
            for form in entry.get("forms") or []:
                if set(form.get("tags") or []) & SKIP:
                    continue
                resolved = accented(form.get("form") or "")
                if resolved is not None:
                    word, at = resolved
                    found[word][(at, part)] += 1
    print(f"{lines} entries read, {len(found)} words with a stress")
    return found


def readings_of(word: str, attested: collections.Counter) -> list[tuple[int, int]]:
    """The readings of one spelling, commonest first.

    A spelling with one stress is filed with no part of speech at all: there is
    nothing to disambiguate and the byte is better spent elsewhere.
    """
    weight: collections.Counter = collections.Counter()
    for (at, _), count in attested.items():
        weight[at] += count
    if len(weight) == 1:
        return [(next(iter(weight)), ANY)]

    preferred = COMMONER.get(word)
    best = max(weight.values())
    ordered = sorted(weight.items(), key=lambda pair: (-pair[1], pair[0]))
    readings: list[tuple[int, int]] = []
    for at, count in ordered:
        # A reading attested a quarter as often as the best one is more likely
        # a stray entry than a second word, unless the table above names it.
        if count * 4 < best and at != preferred:
            continue
        parts: collections.Counter = collections.Counter()
        for (this, part), n in attested.items():
            if this == at:
                parts[part] += n
        readings.append((at, parts.most_common(1)[0][0]))
    if preferred is not None:
        readings.sort(key=lambda reading: reading[0] != preferred)
    return readings[:MAX_READINGS]


def pack(table: dict[str, list[tuple[int, int]]]) -> bytes:
    """Front-code the sorted table, deflate it, and put a header on the front."""
    words = sorted(table)
    body = bytearray()
    offsets: list[int] = []
    previous = b""

    for index, word in enumerate(words):
        key = bytes(CODE[letter] for letter in word)
        if index % BLOCK == 0:
            offsets.append(len(body))
            shared = 0
        else:
            shared = 0
            while (
                shared < min(len(previous), len(key))
                and previous[shared] == key[shared]
            ):
                shared += 1
        rest = key[shared:]
        readings = table[word]
        body.append(shared)
        body.append(len(rest) | ((len(readings) - 1) << 6))
        body += rest
        for at, part in readings:
            body.append((part << 5) | at)
        previous = key

    payload = zlib.compress(bytes(body), 9)
    header = MAGIC + struct.pack(
        "<BBHIIII",
        len(ALPHABET),
        BLOCK,
        0,
        len(words),
        len(offsets),
        len(body),
        len(payload),
    )
    return header + b"".join(struct.pack("<I", at) for at in offsets) + payload


def build(source: Path, out: Path) -> None:
    found = read_entries(source)
    table = {word: readings_of(word, counts) for word, counts in found.items()}

    homographs = sum(1 for readings in table.values() if len(readings) > 1)
    blob = pack(table)
    out.write_bytes(blob)

    print(f"{len(table)} words, {homographs} of them with more than one reading")
    print(f"{out} is {len(blob) / 1e6:.2f} MB")
    for word in sorted(COMMONER):
        readings = table.get(word)
        if readings is None:
            print(f"  warning: {word} is not in the source at all")
        elif readings[0][0] != COMMONER[word]:
            print(f"  warning: {word} did not take the reading COMMONER names")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--source", default=SOURCE, help="where the extraction lives")
    parser.add_argument(
        "--from", dest="local", type=Path, help="an extraction already on disk"
    )
    parser.add_argument(
        "--keep", type=Path, help="where to save the download so it is fetched once"
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent
        / "core"
        / "src"
        / "narrate"
        / "stress.bin",
        help="the blob the crate includes",
    )
    arguments = parser.parse_args()

    source = arguments.local or fetch(arguments.source, arguments.keep)
    if not source.exists():
        print(f"{source} is not there", file=sys.stderr)
        return 1
    build(source, arguments.out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
