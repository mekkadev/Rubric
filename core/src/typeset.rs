//! Micro-typography: non-breaking spaces, per-language quotation marks, one
//! ellipsis instead of three dots.
//!
//! Runs once at import, after sanitising and before storage:
//!
//! ```text
//! formats::* ──> sanitize::clean_fragment ──> typeset ──> store
//! ```
//!
//! That order is a contract. Every character offset in the product is counted
//! by [`crate::sanitize::text_of`] over the chapter HTML *as stored*, and this
//! pass changes that text (three dots become one character, repeated spaces
//! collapse). Run it any later and every offset in every book shifts.
//!
//! It touches text nodes only: never the inside of `<pre>` or `<code>`, never
//! attribute values, never the spelling of a word. The only characters it may
//! introduce are spaces, dashes, quotation marks and the ellipsis.

use crate::model::ParsedBook;
use crate::sanitize::{breaks_text, decode_entities, Scanner, Token};

pub const NBSP: char = '\u{A0}';

/// What German sets between the two halves of `z. B.`, where a full space would
/// read as two abbreviations.
pub const NARROW_NBSP: char = '\u{202F}';

/// `Other` gets only the rules no language disagrees about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ru,
    De,
    En,
    Other,
}

impl Lang {
    /// Accepts BCP-47 or the ISO 639-2 codes an EPUB's `dc:language` may carry.
    /// Only the primary subtag matters: `de-AT` is `de`.
    pub fn of(tag: &str) -> Lang {
        let base = tag.trim().split(['-', '_']).next().unwrap_or("");
        for (lang, codes) in [
            (Lang::Ru, ["ru", "rus"]),
            (Lang::De, ["de", "deu"]),
            (Lang::En, ["en", "eng"]),
        ] {
            if codes.iter().any(|c| base.eq_ignore_ascii_case(c)) {
                return lang;
            }
        }
        // `ger` is German's other ISO 639-2 code, the only one that does not
        // share its first three letters with the tag above.
        if base.eq_ignore_ascii_case("ger") {
            return Lang::De;
        }
        Lang::Other
    }
}

/// `lang` is the book's language; an element carrying its own `lang` attribute
/// overrides it for its subtree. Input is expected to have been through
/// [`crate::sanitize::clean_fragment`]. Text is re-escaped on the way out, but
/// a `&nbsp;` comes back as the character it stands for — which is what
/// [`crate::sanitize::text_of`] already saw, so no offset moves.
pub fn fragment(html: &str, lang: Lang) -> String {
    let mut cells = read(html, lang, true);
    typeset(&mut cells);
    write(&cells, true)
}

/// The same rules over plain text: nothing is decoded and nothing is escaped.
pub fn plain(text: &str, lang: Lang) -> String {
    let mut cells = read(text, lang, false);
    typeset(&mut cells);
    write(&cells, false)
}

/// Must be called between the parse and [`crate::store::Library::insert`]; see
/// the module documentation.
pub fn book(parsed: &mut ParsedBook) {
    let lang = parsed
        .meta
        .language
        .as_deref()
        .map(Lang::of)
        .unwrap_or(Lang::Other);
    for chapter in &mut parsed.chapters {
        chapter.html = fragment(&chapter.html, lang);
        if let Some(title) = chapter.title.as_mut() {
            *title = plain(title, lang);
        }
    }
    for entry in parsed.toc.iter_mut() {
        typeset_toc(entry, lang);
    }
}

fn typeset_toc(entry: &mut crate::model::TocEntry, lang: Lang) {
    entry.title = plain(&entry.title, lang);
    for child in entry.children.iter_mut() {
        typeset_toc(child, lang);
    }
}

/// One position in the flattened document. Flattening lets a rule see `в доме`
/// in `в <em>доме</em>` without building a tree.
enum Cell<'a> {
    /// A character of prose, with the language in force where it stands.
    Ch(char, Lang),
    /// What a rule put in a character's place. Expanded back into `Ch` between
    /// passes, so every pass sees a flat sequence of characters again.
    Text(String, Lang),
    /// Inline markup, copied through and invisible to every rule.
    Tag(&'a str),
    /// Markup a rule may not read across.
    Wall(&'a str),
    /// Text inside `<pre>` or `<code>`. Copied through undecoded and unexamined.
    Verbatim(&'a str),
    /// A character a rule removed.
    Gone,
}

/// Elements with no closing tag, which must not be pushed onto the open stack.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn is_literal(name: &str) -> bool {
    name.eq_ignore_ascii_case("pre") || name.eq_ignore_ascii_case("code")
}

fn is_void(name: &str) -> bool {
    VOID.iter().any(|v| name.eq_ignore_ascii_case(v))
}

fn read(html: &str, lang: Lang, decode: bool) -> Vec<Cell<'_>> {
    let mut cells: Vec<Cell<'_>> = Vec::with_capacity(html.len());
    // One entry per open element, carrying the language it declared if any. The
    // pop-until-match below makes malformed markup degrade into a wrong
    // language rather than a panic.
    let mut open: Vec<(&str, Option<Lang>)> = Vec::new();
    let mut literal = 0usize;
    let mut current = lang;

    for token in Scanner::new(html) {
        match token {
            Token::Text(raw) => {
                if literal > 0 {
                    cells.push(Cell::Verbatim(raw));
                } else if decode {
                    for ch in decode_entities(raw).chars() {
                        cells.push(Cell::Ch(ch, current));
                    }
                } else {
                    for ch in raw.chars() {
                        cells.push(Cell::Ch(ch, current));
                    }
                }
            }
            Token::Open {
                raw,
                name,
                attrs,
                self_closing,
            } => {
                let wall = literal > 0 || is_literal(name) || breaks_text(name);
                cells.push(if wall {
                    Cell::Wall(raw)
                } else {
                    Cell::Tag(raw)
                });
                if self_closing || is_void(name) {
                    continue;
                }
                if is_literal(name) {
                    literal += 1;
                }
                open.push((name, declared_lang(attrs)));
                current = in_force(&open, lang);
            }
            Token::Close { raw, name } => {
                if is_literal(name) && literal > 0 {
                    literal -= 1;
                }
                let wall = literal > 0 || is_literal(name) || breaks_text(name);
                cells.push(if wall {
                    Cell::Wall(raw)
                } else {
                    Cell::Tag(raw)
                });
                if let Some(at) = open.iter().rposition(|(n, _)| n.eq_ignore_ascii_case(name)) {
                    open.truncate(at);
                }
                current = in_force(&open, lang);
            }
            Token::Other(raw) => cells.push(Cell::Tag(raw)),
        }
    }
    cells
}

fn in_force(open: &[(&str, Option<Lang>)], fallback: Lang) -> Lang {
    open.iter()
        .rev()
        .find_map(|(_, lang)| *lang)
        .unwrap_or(fallback)
}

/// `xml:lang` is tried first because `lang` is a suffix of it.
fn declared_lang(attrs: &str) -> Option<Lang> {
    let lower = attrs.to_ascii_lowercase();
    attr(&lower, "xml:lang")
        .or_else(|| attr(&lower, "lang"))
        .map(|value| Lang::of(&value))
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut from = 0usize;
    while let Some(hit) = attrs[from..].find(name) {
        let at = from + hit;
        from = at + name.len();
        let before_ok = at == 0 || bytes[at - 1].is_ascii_whitespace();
        let mut i = from;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if !before_ok || i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let quote = bytes.get(i).copied();
        if quote == Some(b'"') || quote == Some(b'\'') {
            let close = quote.unwrap();
            let start = i + 1;
            let end = attrs[start..]
                .find(close as char)
                .map(|o| start + o)
                .unwrap_or(attrs.len());
            return Some(attrs[start..end].to_string());
        }
        let start = i;
        let end = attrs[start..]
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .map(|o| start + o)
            .unwrap_or(attrs.len());
        if end > start {
            return Some(attrs[start..end].to_string());
        }
    }
    None
}

fn write(cells: &[Cell<'_>], escape: bool) -> String {
    let mut out = String::with_capacity(cells.len() + cells.len() / 4);
    for cell in cells {
        match cell {
            Cell::Ch(ch, _) => push(&mut out, *ch, escape),
            Cell::Text(text, _) => {
                for ch in text.chars() {
                    push(&mut out, ch, escape);
                }
            }
            Cell::Tag(raw) | Cell::Wall(raw) | Cell::Verbatim(raw) => out.push_str(raw),
            Cell::Gone => {}
        }
    }
    out
}

fn push(out: &mut String, ch: char, escape: bool) {
    match (escape, ch) {
        (true, '&') => out.push_str("&amp;"),
        (true, '<') => out.push_str("&lt;"),
        (true, '>') => out.push_str("&gt;"),
        _ => out.push(ch),
    }
}

/// One rewrite: the run positions `[at, at + len)` become `with`.
struct Edit {
    at: usize,
    len: usize,
    with: String,
}

impl Edit {
    fn one(at: usize, ch: char) -> Edit {
        Edit {
            at,
            len: 1,
            with: ch.to_string(),
        }
    }

    fn drop(at: usize) -> Edit {
        Edit {
            at,
            len: 1,
            with: String::new(),
        }
    }
}

/// The rule order is load-bearing: spaces first so later rules see single
/// spaces; marks before quotes, which decide opener from closer by what stands
/// before them; binding before brackets, whose closing up removes spaces a
/// binding rule still needs to see.
fn typeset(cells: &mut Vec<Cell<'_>>) {
    for rule in [
        rule_spaces as fn(&[char], &[Lang]) -> Vec<Edit>,
        rule_marks,
        rule_quotes,
        rule_binding,
        rule_brackets,
    ] {
        pass(cells, rule);
    }
}

fn pass(cells: &mut Vec<Cell<'_>>, rule: fn(&[char], &[Lang]) -> Vec<Edit>) {
    for run in runs(cells) {
        let text: Vec<char> = run.iter().map(|(_, ch)| *ch).collect();
        let langs: Vec<Lang> = run
            .iter()
            .map(|(at, _)| match cells[*at] {
                Cell::Ch(_, lang) => lang,
                _ => Lang::Other,
            })
            .collect();
        for edit in rule(&text, &langs) {
            cells[run[edit.at].0] = Cell::Text(edit.with, langs[edit.at]);
            for gone in run.iter().take(edit.at + edit.len).skip(edit.at + 1) {
                cells[gone.0] = Cell::Gone;
            }
        }
    }
    let done = std::mem::take(cells);
    *cells = compact(done);
}

/// The characters between two walls, each with the cell it came from. Inline
/// markup is skipped, which is what makes `в <em>доме</em>` a single run.
fn runs(cells: &[Cell<'_>]) -> Vec<Vec<(usize, char)>> {
    let mut all = Vec::new();
    let mut current: Vec<(usize, char)> = Vec::new();
    for (at, cell) in cells.iter().enumerate() {
        match cell {
            Cell::Ch(ch, _) => current.push((at, *ch)),
            Cell::Tag(_) | Cell::Gone => {}
            _ => {
                if !current.is_empty() {
                    all.push(std::mem::take(&mut current));
                }
            }
        }
    }
    if !current.is_empty() {
        all.push(current);
    }
    all
}

fn compact(cells: Vec<Cell<'_>>) -> Vec<Cell<'_>> {
    let mut out = Vec::with_capacity(cells.len());
    for cell in cells {
        match cell {
            Cell::Gone => {}
            Cell::Text(text, lang) => out.extend(text.chars().map(|ch| Cell::Ch(ch, lang))),
            other => out.push(other),
        }
    }
    out
}

fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{0C}')
}

/// A space of any kind, non-breaking ones included: asks "is there room here",
/// not "may I collapse this".
fn is_blank(ch: char) -> bool {
    is_space(ch) || ch == NBSP || ch == NARROW_NBSP
}

/// Runs of ASCII whitespace become one space. A non-breaking space is not
/// whitespace and is left where it was, including one the book itself set.
fn rule_spaces(text: &[char], _langs: &[Lang]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if !is_space(text[at]) {
            at += 1;
            continue;
        }
        let mut end = at;
        while end < text.len() && is_space(text[end]) {
            end += 1;
        }
        if end - at > 1 || text[at] != ' ' {
            edits.push(Edit {
                at,
                len: end - at,
                with: " ".to_string(),
            });
        }
        at = end;
    }
    edits
}

/// Three dots become one ellipsis; two hyphens an en dash, three an em dash; a
/// hyphen between two figures an en dash, since `1914-1918` is a range. Four or
/// more of either is a typist's rule or a redaction and is left alone.
fn rule_marks(text: &[char], _langs: &[Lang]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let ch = text[at];
        if ch != '.' && ch != '-' {
            at += 1;
            continue;
        }
        let mut end = at;
        while end < text.len() && text[end] == ch {
            end += 1;
        }
        let with = match (ch, end - at) {
            ('.', 3) => Some('…'),
            ('-', 3) => Some('—'),
            ('-', 2) => Some('–'),
            ('-', 1) => {
                let between_figures = at > 0
                    && text[at - 1].is_ascii_digit()
                    && text.get(end).is_some_and(char::is_ascii_digit);
                between_figures.then_some('–')
            }
            _ => None,
        };
        if let Some(with) = with {
            edits.push(Edit {
                at,
                len: end - at,
                with: with.to_string(),
            });
        }
        at = end;
    }
    edits
}

fn is_double_quote(ch: char) -> bool {
    matches!(ch, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}' | '«' | '»')
}

fn is_single_quote(ch: char) -> bool {
    matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}')
}

fn is_open_quote(ch: char) -> bool {
    matches!(ch, '«' | '\u{201E}' | '\u{201C}' | '\u{2018}' | '\u{201A}')
}

/// Decided by what stands beside the mark and never by which glyph it is, which
/// is what makes the pass idempotent: German closes on U+201C and English opens
/// on it, and only the context tells the two apart.
fn opens_here(text: &[char], at: usize) -> bool {
    // Nothing opens against a space or against the end of a line.
    if text.get(at + 1).is_none_or(|ch| is_blank(*ch)) {
        return false;
    }
    if at == 0 {
        return true;
    }
    let before = text[at - 1];
    is_blank(before) || matches!(before, '(' | '[' | '{' | '—' | '–') || is_open_quote(before)
}

/// Russian nests a second double inside the outer pair; German and English nest
/// a single.
fn double_pair(lang: Lang, level: usize) -> (char, char) {
    match (lang, level) {
        (Lang::Ru, 0) => ('«', '»'),
        (Lang::Ru, _) => ('\u{201E}', '\u{201C}'),
        (Lang::De, 0) => ('\u{201E}', '\u{201C}'),
        (Lang::De, _) => ('\u{201A}', '\u{2018}'),
        (Lang::En, 0) => ('\u{201C}', '\u{201D}'),
        (Lang::En, _) => ('\u{2018}', '\u{2019}'),
        (Lang::Other, _) => ('"', '"'),
    }
}

fn single_pair(lang: Lang) -> (char, char) {
    match lang {
        Lang::De => ('\u{201A}', '\u{2018}'),
        Lang::En => ('\u{2018}', '\u{2019}'),
        _ => ('\'', '\''),
    }
}

/// Elisions that open on an apostrophe, not a quotation mark. Kept short on
/// purpose: every entry is a word English uses no other way.
const EN_ELISIONS: [&str; 10] = [
    "tis", "twas", "twere", "em", "im", "til", "till", "neath", "gainst", "cause",
];

fn rule_quotes(text: &[char], langs: &[Lang]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut doubles = 0usize;
    let mut singles = 0usize;

    for at in 0..text.len() {
        let lang = langs[at];
        if lang == Lang::Other {
            continue;
        }
        let ch = text[at];
        let before = if at > 0 { Some(text[at - 1]) } else { None };
        let after = text.get(at + 1).copied();

        if is_double_quote(ch) {
            let opening = opens_here(text, at);
            let level = if opening {
                doubles
            } else {
                doubles.saturating_sub(1)
            };
            let (open, close) = double_pair(lang, level);
            let want = if opening { open } else { close };
            doubles = if opening {
                doubles + 1
            } else {
                doubles.saturating_sub(1)
            };
            if want != ch {
                edits.push(Edit::one(at, want));
            }
            continue;
        }

        if !is_single_quote(ch) {
            continue;
        }

        // An apostrophe inside a word is an apostrophe in every language, and
        // it is U+2019 — never the vertical typewriter mark.
        let inside_word = before.is_some_and(|b| b.is_alphanumeric())
            && after.is_some_and(|a| a.is_alphanumeric());
        if inside_word {
            if ch != '\u{2019}' {
                edits.push(Edit::one(at, '\u{2019}'));
            }
            continue;
        }
        // Russian sets no single quotation marks, so a lone one is an
        // apostrophe or a typewriter mark; neither is ours to re-cut.
        if lang == Lang::Ru {
            continue;
        }

        let opening = opens_here(text, at) && !is_elision(text, at, lang);
        let (open, close) = single_pair(lang);
        let want = if opening {
            singles += 1;
            open
        } else if singles > 0 {
            singles -= 1;
            close
        } else {
            // Closes nothing: a possessive plural or an elision, both of which
            // take the apostrophe.
            '\u{2019}'
        };
        if want != ch {
            edits.push(Edit::one(at, want));
        }
    }
    edits
}

fn is_elision(text: &[char], at: usize, lang: Lang) -> bool {
    if lang != Lang::En {
        return false;
    }
    // '90s: the century, not a quotation.
    if text.get(at + 1).is_some_and(char::is_ascii_digit) {
        return true;
    }
    let mut end = at + 1;
    while end < text.len() && text[end].is_alphabetic() {
        end += 1;
    }
    let word: String = text[at + 1..end].iter().collect::<String>().to_lowercase();
    EN_ELISIONS.contains(&word.as_str())
}

/// Units that bind to the figure before them. Must stay a list, not "any short
/// word": `5 лет` is a number and a noun, `5 км` is a quantity.
const UNITS_RU: [&str; 22] = [
    "м", "см", "мм", "км", "кг", "г", "мг", "т", "л", "мл", "ч", "мин", "с", "сек", "руб", "коп",
    "в", "вв", "гг", "тыс", "млн", "млрд",
];
const UNITS_DE: [&str; 18] = [
    "m", "cm", "mm", "km", "kg", "g", "mg", "t", "l", "ml", "h", "min", "s", "Uhr", "Mio", "Mrd",
    "Jh", "Prozent",
];
const UNITS_EN: [&str; 22] = [
    "m", "cm", "mm", "km", "kg", "g", "mg", "t", "l", "ml", "h", "min", "s", "ft", "in", "mi",
    "yd", "lb", "lbs", "oz", "am", "pm",
];

fn is_unit_sign(ch: char) -> bool {
    matches!(
        ch,
        '%' | '°' | '‰' | '№' | '§' | '×' | '€' | '£' | '$' | '₽'
    )
}

/// Words that stand before a figure and must not be parted from it.
const REFS_RU: [&str; 12] = [
    "с", "стр", "гл", "п", "пп", "рис", "табл", "т", "ч", "кн", "изд", "№",
];
const REFS_DE: [&str; 5] = ["nr", "s", "abb", "kap", "bd"];
const REFS_EN: [&str; 10] = [
    "fig", "p", "pp", "no", "ch", "vol", "eq", "sec", "figs", "chap",
];

/// Titles that bind to the name they stand before.
const TITLES_EN: [&str; 12] = [
    "mr", "mrs", "ms", "dr", "prof", "st", "mt", "rev", "hon", "sr", "jr", "messrs",
];

/// Russian's one-letter words: the letters that look like an initial but may be
/// a word ending a sentence. See [`binds_initial_to_surname`].
const RU_WORD_LETTERS: [char; 8] = ['А', 'В', 'И', 'К', 'О', 'С', 'У', 'Я'];

/// One- and two-letter prepositions, conjunctions and particles that may not be
/// left at the end of a line. Must stay a list, not "any short word": binding
/// every two-letter word costs more justification than it is worth.
#[rustfmt::skip]
const RU_SHORT: [&str; 28] = [
    "в", "во", "к", "ко", "о", "об", "от", "до", "из", "за", "на", "по", "с", "со", "у",
    "и", "а", "но", "да", "то", "ли", "же", "не", "ни", "бы", "уж", "аж", "ну",
];

fn is_cyrillic(ch: char) -> bool {
    matches!(ch, '\u{400}'..='\u{4FF}' | '\u{500}'..='\u{52F}')
}

/// The word ending exactly at `end`: `стр.` is not one, nor is `Я.`.
fn word_before(text: &[char], end: usize) -> Option<String> {
    let mut start = end;
    while start > 0 && text[start - 1].is_alphabetic() {
        start -= 1;
    }
    if start == end {
        return None;
    }
    if start > 0 && text[start - 1].is_alphanumeric() {
        return None;
    }
    Some(text[start..end].iter().collect())
}

/// The word ending at `end`, ignoring one full stop: `стр.` reads as `стр`.
/// `None` if there is no whole word there.
fn label_before(text: &[char], end: usize) -> Option<String> {
    let mut stop = end;
    if stop > 0 && text[stop - 1] == '.' {
        stop -= 1;
    }
    let mut start = stop;
    while start > 0 && text[start - 1].is_alphabetic() {
        start -= 1;
    }
    if start == stop {
        return None;
    }
    if start > 0 && text[start - 1].is_alphanumeric() {
        return None;
    }
    Some(text[start..stop].iter().collect())
}

fn word_after(text: &[char], at: usize) -> String {
    let mut end = at;
    while end < text.len() && text[end].is_alphabetic() {
        end += 1;
    }
    text[at..end].iter().collect()
}

fn in_list(list: &[&str], word: &str) -> bool {
    let folded = word.to_lowercase();
    list.iter().any(|entry| entry.to_lowercase() == folded)
}

/// Whether a letter and full stop at `[letter, letter + 1]` read as an initial
/// rather than as a word that ended a sentence.
fn is_initial(text: &[char], letter: usize) -> bool {
    text.get(letter).is_some_and(|ch| ch.is_uppercase())
        && text.get(letter + 1) == Some(&'.')
        && (letter == 0 || !text[letter - 1].is_alphanumeric())
}

/// `А. Пушкин` and a sentence opening on `Я.` are the same shape. An initial at
/// a sentence start whose letter is also a Russian word is left alone; a full
/// stop belonging to another initial is not a sentence ending, so
/// `А. С. Пушкин` still binds on both spaces.
fn binds_initial_to_surname(text: &[char], letter: usize) -> bool {
    let mut before = letter;
    while before > 0 && is_blank(text[before - 1]) {
        before -= 1;
    }
    let sentence_start = if before == 0 {
        true
    } else {
        let prev = text[before - 1];
        matches!(prev, '.' | '!' | '?' | '…') && !(prev == '.' && is_initial(text, before - 2))
    };
    !(sentence_start && RU_WORD_LETTERS.contains(&text[letter]))
}

/// The only pass that reads the language.
fn rule_binding(text: &[char], langs: &[Lang]) -> Vec<Edit> {
    let mut edits = Vec::new();
    for at in 0..text.len() {
        if text[at] != ' ' {
            continue;
        }
        let edit = match langs[at] {
            Lang::Ru => bind_ru(text, at),
            Lang::De => bind_de(text, at),
            Lang::En => bind_en(text, at),
            Lang::Other => None,
        };
        if let Some(edit) = edit {
            edits.push(edit);
        }
    }
    edits
}

fn bind_ru(text: &[char], at: usize) -> Option<Edit> {
    let before = if at > 0 { Some(text[at - 1]) } else { None };
    let after = text.get(at + 1).copied()?;

    // A dash may not begin a line, so it is tied to the word before it. A dash
    // opening a line of dialogue has no word before it and is left alone.
    if after == '—' && before.is_some_and(|b| !is_blank(b)) {
        return Some(Edit::one(at, NBSP));
    }

    // Initials: `Л. Н.` and then `Н. Толстой`.
    if at >= 2 && is_initial(text, at - 2) {
        let next_is_initial = after.is_uppercase() && text.get(at + 2) == Some(&'.');
        let next_is_surname = after.is_uppercase()
            && text
                .get(at + 2)
                .is_some_and(|ch| ch.is_lowercase() && ch.is_alphabetic());
        if next_is_initial || (next_is_surname && binds_initial_to_surname(text, at - 2)) {
            return Some(Edit::one(at, NBSP));
        }
    }

    // `№ 7`, `с. 42`, `стр. 12`.
    if after.is_ascii_digit() {
        if before.is_some_and(is_unit_sign) {
            return Some(Edit::one(at, NBSP));
        }
        if label_before(text, at).is_some_and(|word| in_list(&REFS_RU, &word)) {
            return Some(Edit::one(at, NBSP));
        }
    }

    // `5 км`, `1905 г.`
    if before.is_some_and(|b| b.is_ascii_digit())
        && (is_unit_sign(after) || in_list(&UNITS_RU, &word_after(text, at + 1)))
    {
        return Some(Edit::one(at, NBSP));
    }

    // A line must not end on `в`.
    let short = word_before(text, at)?;
    if short.chars().all(is_cyrillic)
        && in_list(&RU_SHORT, &short)
        && (after.is_alphanumeric() || is_open_quote(after) || after == '—')
    {
        return Some(Edit::one(at, NBSP));
    }
    None
}

fn bind_de(text: &[char], at: usize) -> Option<Edit> {
    let before = if at > 0 { Some(text[at - 1]) } else { None };
    let after = text.get(at + 1).copied()?;

    // `z. B.`, `d. h.`, `u. a.` — one abbreviation, so a narrow space and no
    // break. A full space here reads as two separate abbreviations.
    if at >= 2 && before == Some('.') && text.get(at + 2) == Some(&'.') {
        let first = text[at - 2].to_lowercase().next()?;
        let second = after.to_lowercase().next()?;
        let single = at == 2 || !text[at - 3].is_alphanumeric();
        if single && [('z', 'b'), ('d', 'h'), ('u', 'a')].contains(&(first, second)) {
            return Some(Edit::one(at, NARROW_NBSP));
        }
    }

    // `§ 12`, `Nr. 5`.
    if after.is_ascii_digit() {
        if before.is_some_and(is_unit_sign) {
            return Some(Edit::one(at, NBSP));
        }
        if label_before(text, at).is_some_and(|word| in_list(&REFS_DE, &word)) {
            return Some(Edit::one(at, NBSP));
        }
    }

    // `5 km`, `20 °C`.
    if before.is_some_and(|b| b.is_ascii_digit())
        && (is_unit_sign(after) || in_list(&UNITS_DE, &word_after(text, at + 1)))
    {
        return Some(Edit::one(at, NBSP));
    }
    None
}

fn bind_en(text: &[char], at: usize) -> Option<Edit> {
    let before = if at > 0 { Some(text[at - 1]) } else { None };
    let after = text.get(at + 1).copied()?;

    // English sets an em dash closed up. Only between two words: a dash that
    // opens a line has nothing to close up against.
    if after == '—' && has_word_beside(text, at + 1) {
        return Some(Edit::drop(at));
    }
    if before == Some('—') && has_word_beside(text, at - 1) {
        return Some(Edit::drop(at));
    }

    // `Mr Smith`, `Dr. Watson`.
    if after.is_alphabetic() && after.is_uppercase() {
        if let Some(word) = label_before(text, at) {
            if in_list(&TITLES_EN, &word) {
                return Some(Edit::one(at, NBSP));
            }
        }
    }

    // `Fig. 3`, `p. 42`, `Vol. II`.
    let reference = after.is_ascii_digit() || matches!(after, 'I' | 'V' | 'X' | 'L' | 'C');
    if reference {
        if before.is_some_and(is_unit_sign) {
            return Some(Edit::one(at, NBSP));
        }
        if label_before(text, at).is_some_and(|word| in_list(&REFS_EN, &word)) {
            return Some(Edit::one(at, NBSP));
        }
    }

    // `12 km`.
    if before.is_some_and(|b| b.is_ascii_digit())
        && (is_unit_sign(after) || in_list(&UNITS_EN, &word_after(text, at + 1)))
    {
        return Some(Edit::one(at, NBSP));
    }
    None
}

/// Whether the mark at `at` has a word on both sides, spaces aside.
fn has_word_beside(text: &[char], at: usize) -> bool {
    let mut left = at;
    while left > 0 && is_blank(text[left - 1]) {
        left -= 1;
    }
    let mut right = at + 1;
    while right < text.len() && is_blank(text[right]) {
        right += 1;
    }
    left > 0 && right < text.len()
}

/// A space after an opening bracket or before a closing one is dropped.
fn rule_brackets(text: &[char], _langs: &[Lang]) -> Vec<Edit> {
    let mut edits = Vec::new();
    for at in 0..text.len() {
        if text[at] != ' ' {
            continue;
        }
        let opened = at > 0 && matches!(text[at - 1], '(' | '[' | '{');
        let closing = text
            .get(at + 1)
            .is_some_and(|ch| matches!(ch, ')' | ']' | '}'));
        if opened || closing {
            edits.push(Edit::drop(at));
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row is `(language, source, what the page should hold)`. Non-breaking
    /// characters are written as escapes on purpose: an invisible one pasted
    /// into a test is a test nobody can read.
    const TABLE: &[(Lang, &str, &str)] = &[
        // Russian: short words bind
        (Lang::Ru, "в доме", "в\u{A0}доме"),
        (Lang::Ru, "не он", "не\u{A0}он"),
        (Lang::Ru, "и вот", "и\u{A0}вот"),
        (Lang::Ru, "он был в доме", "он был в\u{A0}доме"),
        (Lang::Ru, "дом был большой", "дом был большой"),
        // Russian: initials, figures, references
        (Lang::Ru, "Л. Н. Толстой", "Л.\u{A0}Н.\u{A0}Толстой"),
        (Lang::Ru, "А. С. Пушкин", "А.\u{A0}С.\u{A0}Пушкин"),
        (Lang::Ru, "написал А. Пушкин", "написал А.\u{A0}Пушкин"),
        (Lang::Ru, "Я. Потом он ушёл", "Я. Потом он ушёл"),
        (Lang::Ru, "5 км", "5\u{A0}км"),
        (Lang::Ru, "1905 г.", "1905\u{A0}г."),
        (Lang::Ru, "с. 42", "с.\u{A0}42"),
        (Lang::Ru, "№ 7", "№\u{A0}7"),
        (Lang::Ru, "стр. 12", "стр.\u{A0}12"),
        (Lang::Ru, "5 лет", "5 лет"),
        // Russian: dashes
        (Lang::Ru, "он — поэт", "он\u{A0}— поэт"),
        (Lang::Ru, "— Здравствуйте", "— Здравствуйте"),
        (Lang::Ru, "1914-1918", "1914–1918"),
        // Russian: quotation marks and the ellipsis
        (Lang::Ru, "\"Война и мир\"", "«Война и\u{A0}мир»"),
        (Lang::Ru, "\"он сказал \"да\" ей\"", "«он сказал „да“ ей»"),
        (Lang::Ru, "«Война и мир»", "«Война и\u{A0}мир»"),
        (Lang::Ru, "ну...", "ну…"),
        // German
        (Lang::De, "\"Das Haus\"", "\u{201E}Das Haus\u{201C}"),
        (
            Lang::De,
            "\"er sagte \"ja\" dazu\"",
            "\u{201E}er sagte \u{201A}ja\u{2018} dazu\u{201C}",
        ),
        (Lang::De, "z. B. Berlin", "z.\u{202F}B. Berlin"),
        (Lang::De, "d. h. heute", "d.\u{202F}h. heute"),
        (Lang::De, "u. a. dort", "u.\u{202F}a. dort"),
        (Lang::De, "5 km", "5\u{A0}km"),
        (Lang::De, "20 °C", "20\u{A0}°C"),
        (Lang::De, "§ 12", "§\u{A0}12"),
        (Lang::De, "Nr. 5", "Nr.\u{A0}5"),
        (Lang::De, "1914-1918", "1914–1918"),
        (Lang::De, "also...", "also…"),
        // English
        (Lang::En, "\"The House\"", "\u{201C}The House\u{201D}"),
        (
            Lang::En,
            "\"he said \"yes\" to it\"",
            "\u{201C}he said \u{2018}yes\u{2019} to it\u{201D}",
        ),
        (Lang::En, "don't", "don\u{2019}t"),
        (Lang::En, "the readers' books", "the readers\u{2019} books"),
        (Lang::En, "the '90s", "the \u{2019}90s"),
        (Lang::En, "Mr Smith", "Mr\u{A0}Smith"),
        (Lang::En, "Fig. 3", "Fig.\u{A0}3"),
        (Lang::En, "p. 42", "p.\u{A0}42"),
        (Lang::En, "12 km", "12\u{A0}km"),
        (Lang::En, "a — b", "a—b"),
        (Lang::En, "1914-1918", "1914–1918"),
        (Lang::En, "well...", "well…"),
        // All three
        (Lang::Ru, "два--три", "два–три"),
        (Lang::De, "zwei--drei", "zwei–drei"),
        (Lang::En, "two--three", "two–three"),
        (Lang::Ru, "слово---слово", "слово—слово"),
        (Lang::De, "Wort---Wort", "Wort—Wort"),
        (Lang::En, "word---word", "word—word"),
        (Lang::Ru, "( да )", "(да)"),
        (Lang::De, "( ja )", "(ja)"),
        (Lang::En, "( yes )", "(yes)"),
        (Lang::Ru, "два  пробела", "два пробела"),
        (Lang::De, "zwei  Leerzeichen", "zwei Leerzeichen"),
        (Lang::En, "two  spaces", "two spaces"),
    ];

    #[test]
    fn the_table_holds() {
        let mut wrong = Vec::new();
        for (lang, before, after) in TABLE {
            let got = plain(before, *lang);
            if got != *after {
                wrong.push(format!(
                    "{lang:?} {before:?}\n  want {after:?}\n  got  {got:?}"
                ));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn every_row_is_stable_under_a_second_pass() {
        // The pass may run again — on a re-import, on a book someone already
        // typeset — and must be a no-op the second time.
        for (lang, _, after) in TABLE {
            assert_eq!(&plain(after, *lang), after, "{lang:?} {after:?}");
        }
    }

    #[test]
    fn no_rule_changes_what_a_word_says() {
        for (lang, before, after) in TABLE {
            let letters =
                |text: &str| -> String { text.chars().filter(|ch| ch.is_alphanumeric()).collect() };
            assert_eq!(letters(before), letters(after), "{lang:?} {before:?}");
            let _ = plain(before, *lang);
        }
    }

    #[test]
    fn markup_is_copied_through_and_prose_is_set() {
        let got = fragment("<p>в доме...</p>", Lang::Ru);
        assert_eq!(got, "<p>в\u{A0}доме…</p>");
    }

    #[test]
    fn an_inline_tag_does_not_hide_a_word_from_a_rule() {
        // `в` and `доме` are one phrase however the markup is broken up.
        let got = fragment("<p>в <em>доме</em></p>", Lang::Ru);
        assert_eq!(got, "<p>в\u{A0}<em>доме</em></p>");
    }

    #[test]
    fn a_paragraph_boundary_is_a_wall() {
        // `в` ends one paragraph and `доме` begins the next: nothing to bind.
        let got = fragment("<p>в</p><p>доме</p>", Lang::Ru);
        assert_eq!(got, "<p>в</p><p>доме</p>");
    }

    #[test]
    fn pre_and_code_are_never_touched() {
        let source = "<pre>a  --  b...</pre><p>a  --  b...</p>";
        let got = fragment(source, Lang::En);
        assert!(got.starts_with("<pre>a  --  b...</pre>"), "{got}");
        assert!(got.ends_with("<p>a – b…</p>"), "{got}");

        let inline = fragment("<p>see <code>x  --  y</code> now</p>", Lang::En);
        assert_eq!(inline, "<p>see <code>x  --  y</code> now</p>");
    }

    #[test]
    fn attribute_values_are_never_touched() {
        let source = "<p><a href=\"res:a--b\" title=\"x  --  y...\">в доме</a></p>";
        let got = fragment(source, Lang::Ru);
        assert!(got.contains("href=\"res:a--b\""), "{got}");
        assert!(got.contains("title=\"x  --  y...\""), "{got}");
        assert!(got.contains("в\u{A0}доме"), "{got}");
    }

    #[test]
    fn an_element_may_declare_its_own_language() {
        // A German epigraph inside a Russian chapter gets German quotes, and
        // the Russian around it keeps its own.
        let source = "<p>он читал <span lang=\"de\">\"Das Haus\"</span> и \"дом\"</p>";
        let got = fragment(source, Lang::Ru);
        assert!(
            got.contains("<span lang=\"de\">\u{201E}Das Haus\u{201C}</span>"),
            "{got}"
        );
        assert!(got.contains("«дом»"), "{got}");
    }

    #[test]
    fn a_declared_language_is_given_back_at_the_closing_tag() {
        let source = "<p><span lang=\"en\">\"a\"</span> \"дом\"</p>";
        let got = fragment(source, Lang::Ru);
        assert!(got.contains("\u{201C}a\u{201D}"), "{got}");
        assert!(got.contains("«дом»"), "{got}");
    }

    #[test]
    fn entities_survive_as_the_characters_they_stand_for() {
        let got = fragment("<p>a &amp; b &mdash; c&nbsp;d</p>", Lang::Ru);
        assert_eq!(got, "<p>a &amp; b\u{A0}— c\u{A0}d</p>");
    }

    #[test]
    fn markup_characters_in_prose_stay_escaped() {
        let got = fragment("<p>a &lt; b &amp;&amp; c &gt; d</p>", Lang::En);
        assert_eq!(got, "<p>a &lt; b &amp;&amp; c &gt; d</p>");
    }

    #[test]
    fn an_unknown_language_gets_only_the_rules_no_language_disagrees_about() {
        let got = plain("\"mot\" -- deux...", Lang::Other);
        assert_eq!(got, "\"mot\" – deux…", "quotes are left alone");
    }

    #[test]
    fn language_tags_are_read_the_way_books_write_them() {
        for tag in ["ru", "ru-RU", "RU", "rus"] {
            assert_eq!(Lang::of(tag), Lang::Ru, "{tag}");
        }
        for tag in ["de", "de-AT", "deu", "ger"] {
            assert_eq!(Lang::of(tag), Lang::De, "{tag}");
        }
        for tag in ["en", "en-GB", "eng"] {
            assert_eq!(Lang::of(tag), Lang::En, "{tag}");
        }
        for tag in ["fr", "", "zh-Hans"] {
            assert_eq!(Lang::of(tag), Lang::Other, "{tag}");
        }
    }

    #[test]
    fn the_offsets_the_marks_are_stored_against_are_the_typeset_ones() {
        // The point of running before storage: `text_of` over the stored HTML
        // is what every offset in the product counts, and it counts the
        // ellipsis as one character.
        let source = "<p>well...</p>";
        assert_eq!(crate::sanitize::text_of(source).chars().count(), 7);
        let set = fragment(source, Lang::En);
        assert_eq!(crate::sanitize::text_of(&set).chars().count(), 5);
    }

    #[test]
    fn a_book_is_set_in_its_own_language() {
        use crate::model::{BookMeta, Chapter, Format};

        let mut parsed = ParsedBook {
            meta: BookMeta {
                title: "Война и мир".to_string(),
                language: Some("ru-RU".to_string()),
                ..BookMeta::default()
            },
            format: Format::Txt,
            chapters: vec![Chapter {
                id: "one".to_string(),
                title: Some("Глава I...".to_string()),
                html: "<p>он жил в доме</p>".to_string(),
            }],
            toc: Vec::new(),
            cover: None,
            resources: Vec::new(),
        };
        book(&mut parsed);
        assert_eq!(parsed.chapters[0].html, "<p>он жил в\u{A0}доме</p>");
        assert_eq!(parsed.chapters[0].title.as_deref(), Some("Глава I…"));
    }

    #[test]
    fn a_book_with_no_language_is_left_in_the_shared_rules() {
        use crate::model::{BookMeta, Chapter, Format};

        let mut parsed = ParsedBook {
            meta: BookMeta::default(),
            format: Format::Txt,
            chapters: vec![Chapter {
                id: "one".to_string(),
                title: None,
                html: "<p>\"a\" -- b...</p>".to_string(),
            }],
            toc: Vec::new(),
            cover: None,
            resources: Vec::new(),
        };
        book(&mut parsed);
        assert_eq!(parsed.chapters[0].html, "<p>\"a\" – b…</p>");
    }

    #[test]
    fn malformed_markup_does_not_panic() {
        for source in [
            "<p>в доме",
            "</p></span>в доме",
            "<p><span lang=\"de\">\"x\"</p>",
            "<p>a <b>b</i> c...</p>",
            "<pre>unclosed  --  code",
            "<p attr='<'>в доме</p>",
            "",
            "<>",
        ] {
            let _ = fragment(source, Lang::Ru);
            let _ = fragment(source, Lang::En);
        }
    }

    #[test]
    fn a_whole_chapter_keeps_every_word_it_arrived_with() {
        let source = "<h1>Глава I</h1><p>«Я не знаю, — сказал он, — что тут делать...»</p>\
                      <p>Он ушёл в 1905 г. на 5 км от дома.</p>";
        let got = fragment(source, Lang::Ru);
        let words = |html: &str| -> String {
            crate::sanitize::text_of(html)
                .chars()
                .filter(|ch| ch.is_alphanumeric())
                .collect()
        };
        assert_eq!(words(source), words(&got));
        assert!(got.contains("в\u{A0}1905\u{A0}г."), "{got}");
        assert!(got.contains("5\u{A0}км"), "{got}");
        assert!(got.contains("делать…»"), "{got}");
    }
}
