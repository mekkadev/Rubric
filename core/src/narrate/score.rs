//! The score: a chapter in, the sequence a voice is actually handed.
//!
//! Two thirds of what makes a reading aloud sound mechanical is decided before
//! any voice opens its mouth. A paragraph handed over whole cannot be paused,
//! resumed or followed. "Ch. XIV" is read as letters. A footnote marker sits in
//! the middle of a clause and is read as a number nobody asked for. A line of
//! dialogue runs into its attribution with no breath between them. None of that
//! is the voice's fault, and none of it is fixed by a better voice.
//!
//! So this module does the preparation, and it does it in the coordinate the
//! rest of the product already uses: every [`Utterance`] carries the character
//! offsets of the text it came from, counted into
//! [`crate::sanitize::text_of`] of the same chapter. That is what lets the page
//! follow the voice and the voice resume where the eye stopped, and it is why
//! the walk here reproduces `text_of` exactly rather than approximately — the
//! two are checked against each other in the tests, on a real chapter.
//!
//! What comes out is speakable. Abbreviations that a synthesiser spells out are
//! expanded, a chapter's roman numeral becomes a figure, the dash that opens a
//! line of Russian dialogue is not read as a word, and a footnote marker is not
//! read at all. What is not prose — a page number left in the text, a running
//! head, the contents, an image caption nobody asked for — is not read either.
//!
//! The score decides what is said, in what order, and with what silence between
//! one thing and the next. It expands only what its own cutting depends on: an
//! abbreviation whose stop does not end a sentence, and the numeral after
//! "Chapter". The last turn of the text — figures into words, dates, symbols,
//! the case a Russian numeral governs — is [`mod@crate::narrate::speakable`]'s,
//! and an [`Utterance`] is written to be handed to it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::sanitize::text_of;

/* ---- What a voice is handed --------------------------------------------- */

/// What a passage is, which is how it should be read. The voice changes
/// register between these; the page marks them differently; the pause after
/// each is decided by which one it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UtteranceKind {
    Prose,
    Heading,
    /// Quoted speech, whether it arrived as a block quotation or as a line of
    /// dialogue inside a paragraph.
    Quote,
    Verse,
    Footnote,
    Caption,
}

/// One thing said, and where in the chapter it was said from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Utterance {
    /// Already speakable: expanded, trimmed, with the markers that are not
    /// speech taken out. Never empty and never only whitespace.
    pub text: String,
    /// BCP-47, per span. A French sentence inside a Russian book carries `fr`,
    /// because an English voice reading Russian — or a Russian voice reading
    /// French — is the worst thing a narrator can do.
    pub lang: String,
    /// Character offsets into [`crate::sanitize::text_of`] of the chapter.
    /// These address the text as the reading page sees it, so a highlight
    /// painted from them lands on the words being spoken.
    pub start: usize,
    pub end: usize,
    pub emphasis: bool,
    pub kind: UtteranceKind,
    /// Silence after this utterance, in milliseconds. The difference between a
    /// robot and a reader is mostly here.
    pub pause_after_ms: u32,
}

/// What a footnote does to a reading aloud. Mirrors `FootnoteSpeech` in
/// `src/types.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootnoteSpeech {
    /// The marker is not read and neither is the note.
    Skip,
    /// The note is read at the end of the paragraph that called it, introduced
    /// by nothing at all: the pause does the work.
    #[default]
    After,
    /// The note is read where the marker stood.
    Inline,
}

/// How the score is set. The three pauses are the reader's own settings —
/// `pauseSentence`, `pauseParagraph` and `pauseSection` in `src/types.ts` — and
/// the defaults here are the defaults there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreOptions {
    /// Silence after a sentence, in milliseconds.
    pub sentence: u32,
    /// Silence after a paragraph, in milliseconds.
    pub paragraph: u32,
    /// Silence before and after a heading, and at the end of a chapter, in
    /// milliseconds.
    pub section: u32,
    pub footnotes: FootnoteSpeech,
    /// Whether an image caption is read. Off by default: a caption is written
    /// to be looked at next to the plate, and read aloud it interrupts.
    pub captions: bool,
}

impl Default for ScoreOptions {
    fn default() -> Self {
        ScoreOptions {
            sentence: 250,
            paragraph: 600,
            section: 1_500,
            footnotes: FootnoteSpeech::After,
            captions: false,
        }
    }
}

/// Turn a chapter into the sequence a voice reads.
///
/// `html` is a chapter fragment, normally one that has been through
/// [`crate::sanitize::clean_fragment`]; `lang` is the book's language as the
/// manifest gives it, and may be empty, in which case the chapter's own `lang`
/// attribute is used, and failing that the script it is written in.
pub fn score(html: &str, lang: &str, opts: &ScoreOptions) -> Vec<Utterance> {
    let doc = document_language(html, lang);
    let mut flow = walk(html, &doc);
    mark_languages(&mut flow, &doc);
    mark_notes(&mut flow);
    mark_furniture(&mut flow);
    assemble(&flow, opts)
}

/* ---- The chapter, walked ------------------------------------------------ */

/// One character of the chapter's visible text, and what is true of it.
#[derive(Debug, Clone, Copy)]
struct Mark {
    /// Index into [`Flow::langs`].
    lang: u16,
    /// Set when the book itself said so with a `lang` attribute, which settles
    /// the question and stops the script heuristic looking at it.
    stated: bool,
    emphasis: bool,
    /// A footnote marker, a back-link, a superscript reference: present in the
    /// text, addressed by the offsets, and not spoken.
    suppressed: bool,
}

/// What a block of text is, before the options have their say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Prose,
    Heading,
    Quote,
    Verse,
    Caption,
    /// Inside a `<nav>`: the contents, which are not read.
    Nav,
}

#[derive(Debug, Clone)]
struct Block {
    kind: BlockKind,
    start: usize,
    end: usize,
    /// Offsets where a `<br>` fell, which is where a line of verse ends.
    lines: Vec<usize>,
    /// An `<hr>` stood before this block: a scene break, which takes the
    /// section pause.
    rule_before: bool,
    /// Set on a block the reader never sees as prose: a page number, a running
    /// head, a row of the contents.
    skip: bool,
    /// A note, and the paragraph that called it.
    note_for: Option<NoteCall>,
}

#[derive(Debug, Clone, Copy)]
struct NoteCall {
    /// Index of the block whose marker referred here.
    block: usize,
    /// Offset the marker stood at, for reading the note inline.
    at: usize,
}

#[derive(Debug, Clone)]
struct Link {
    start: usize,
    end: usize,
    /// The fragment it points at, without the `#`.
    target: String,
    /// Inside a `<sup>`, which on its own makes it a reference mark.
    sup: bool,
    block: usize,
}

#[derive(Debug)]
struct Flow {
    text: Vec<char>,
    mark: Vec<Mark>,
    blocks: Vec<Block>,
    links: Vec<Link>,
    /// `id` attributes seen, and the block they landed in.
    ids: Vec<(String, usize)>,
    langs: Vec<String>,
}

impl Flow {
    fn lang_id(&mut self, tag: &str) -> u16 {
        if let Some(index) = self.langs.iter().position(|it| it == tag) {
            return index as u16;
        }
        self.langs.push(tag.to_string());
        (self.langs.len() - 1) as u16
    }

    fn lang_of(&self, id: u16) -> &str {
        self.langs.get(id as usize).map_or("", String::as_str)
    }

    fn slice(&self, start: usize, end: usize) -> &[char] {
        let end = end.min(self.text.len());
        self.text.get(start..end).unwrap_or(&[])
    }
}

/// The element context a character was pushed under.
#[derive(Debug, Clone)]
struct Frame {
    name: String,
    kind: BlockKind,
    lang: u16,
    stated: bool,
    emphasis: bool,
    sup: bool,
    /// Index into [`Flow::links`] of the anchor being read.
    link: Option<usize>,
}

/// Walk the chapter, building its visible text one character at a time
/// alongside what is true of each character.
///
/// The text this produces is, character for character, what
/// [`crate::sanitize::text_of`] produces for the same input — that is the whole
/// point of it, and it is asserted in the tests. The rules are `text_of`'s:
/// character references resolve, runs of whitespace collapse to one space, a
/// block boundary reads as whitespace and an inline one does not, `&nbsp;`
/// survives as a character. Rather than restate the entity tables here, each
/// run of text is decoded by `text_of` itself and the whitespace either side of
/// it is accounted for separately.
fn walk(html: &str, doc: &str) -> Flow {
    let mut flow = Flow {
        text: Vec::new(),
        mark: Vec::new(),
        blocks: Vec::new(),
        links: Vec::new(),
        ids: Vec::new(),
        langs: Vec::new(),
    };
    let root_lang = flow.lang_id(doc);
    let mut frames = vec![Frame {
        name: String::new(),
        kind: BlockKind::Prose,
        lang: root_lang,
        stated: false,
        emphasis: false,
        sup: false,
        link: None,
    }];

    let mut open: Option<Block> = None;
    let mut pending = false;
    let mut skipping: Option<(String, usize)> = None;
    let mut pending_ids: Vec<String> = Vec::new();
    let mut rule_before = false;
    let mut sups: Vec<(usize, usize)> = Vec::new();
    let mut sup_starts: Vec<usize> = Vec::new();

    for token in Scan::new(html) {
        match token {
            Tok::Open {
                name,
                attrs,
                self_closing,
            } => {
                if let Some((tag, depth)) = &mut skipping {
                    if !self_closing && name.eq_ignore_ascii_case(tag) {
                        *depth += 1;
                    }
                    continue;
                }
                if dropped_with_content(name) {
                    pending = true;
                    if !self_closing {
                        skipping = Some((name.to_string(), 1));
                    }
                    continue;
                }

                let block_tag = breaks_text(name);
                if block_tag {
                    pending = true;
                    if !name.eq_ignore_ascii_case("br") {
                        close_block(&mut flow, &mut open);
                        pending_ids.clear();
                    }
                }
                if name.eq_ignore_ascii_case("br") {
                    if let Some(block) = &mut open {
                        block.lines.push(flow.text.len());
                    }
                }
                if name.eq_ignore_ascii_case("hr") {
                    rule_before = true;
                }

                let parent = frames.last().cloned().unwrap_or(Frame {
                    name: String::new(),
                    kind: BlockKind::Prose,
                    lang: root_lang,
                    stated: false,
                    emphasis: false,
                    sup: false,
                    link: None,
                });
                let mut frame = Frame {
                    name: name.to_ascii_lowercase(),
                    ..parent.clone()
                };

                if let Some(tag) = attribute(attrs, "lang").or_else(|| attribute(attrs, "xml:lang"))
                {
                    let tidy = tidy_tag(&tag);
                    if !tidy.is_empty() {
                        frame.lang = flow.lang_id(&tidy);
                        frame.stated = true;
                    }
                }
                if let Some(id) = attribute(attrs, "id") {
                    if !id.is_empty() {
                        match open {
                            Some(_) => flow.ids.push((id, flow.blocks.len())),
                            None => pending_ids.push(id),
                        }
                    }
                }
                frame.kind = kind_for(&frame.name, parent.kind);
                if is_emphatic(&frame.name) {
                    frame.emphasis = true;
                }
                if frame.name == "sup" {
                    frame.sup = true;
                    sup_starts.push(flow.text.len());
                }
                if frame.name == "a" {
                    if let Some(href) = attribute(attrs, "href") {
                        if let Some(target) = href.strip_prefix('#') {
                            if !target.is_empty() {
                                frame.link = Some(flow.links.len());
                                flow.links.push(Link {
                                    start: flow.text.len(),
                                    end: flow.text.len(),
                                    target: target.to_string(),
                                    sup: frame.sup,
                                    block: flow.blocks.len(),
                                });
                            }
                        }
                    }
                }

                if !self_closing && !is_void(&frame.name) {
                    frames.push(frame);
                }
            }
            Tok::Close { name } => {
                if let Some((tag, depth)) = &mut skipping {
                    if name.eq_ignore_ascii_case(tag) {
                        *depth -= 1;
                        if *depth == 0 {
                            skipping = None;
                        }
                    }
                    continue;
                }
                if breaks_text(name) && !name.eq_ignore_ascii_case("br") {
                    pending = true;
                    close_block(&mut flow, &mut open);
                    pending_ids.clear();
                } else if breaks_text(name) {
                    pending = true;
                }

                let lower = name.to_ascii_lowercase();
                if lower == "sup" {
                    if let Some(start) = sup_starts.pop() {
                        sups.push((start, flow.text.len()));
                    }
                }
                if let Some(frame) = frames.last() {
                    if lower == "a" {
                        if let Some(index) = frame.link {
                            if let Some(link) = flow.links.get_mut(index) {
                                link.end = flow.text.len();
                            }
                        }
                    }
                }
                if let Some(at) = frames.iter().rposition(|f| f.name == lower) {
                    if at > 0 {
                        frames.truncate(at);
                    }
                }
            }
            Tok::Text(raw) => {
                if skipping.is_some() {
                    continue;
                }
                let decoded = decode_run(raw);
                if decoded.is_empty() {
                    if !flow.text.is_empty() {
                        pending = true;
                    }
                    continue;
                }
                let frame = match frames.last() {
                    Some(frame) => frame.clone(),
                    None => continue,
                };
                if starts_space(raw) && !flow.text.is_empty() {
                    pending = true;
                }
                let mark = Mark {
                    lang: frame.lang,
                    stated: frame.stated,
                    emphasis: frame.emphasis,
                    suppressed: false,
                };
                if pending && !flow.text.is_empty() {
                    flow.text.push(' ');
                    flow.mark.push(mark);
                }
                pending = false;
                if open.is_none() {
                    open = Some(Block {
                        kind: frame.kind,
                        start: flow.text.len(),
                        end: flow.text.len(),
                        lines: Vec::new(),
                        rule_before,
                        skip: false,
                        note_for: None,
                    });
                    rule_before = false;
                    for id in pending_ids.drain(..) {
                        flow.ids.push((id, flow.blocks.len()));
                    }
                }
                for ch in decoded.chars() {
                    flow.text.push(ch);
                    flow.mark.push(mark);
                }
                if let Some(block) = &mut open {
                    block.end = flow.text.len();
                }
                if ends_space(raw) {
                    pending = true;
                }
            }
            Tok::Other => {}
        }
    }
    close_block(&mut flow, &mut open);

    for (start, end) in sups {
        if is_marker_text(flow.slice(start, end)) {
            suppress(&mut flow, start, end);
        }
    }
    flow
}

fn close_block(flow: &mut Flow, open: &mut Option<Block>) {
    if let Some(block) = open.take() {
        if block.end > block.start {
            flow.blocks.push(block);
        }
    }
}

fn suppress(flow: &mut Flow, start: usize, end: usize) {
    let end = end.min(flow.mark.len());
    if let Some(range) = flow.mark.get_mut(start..end) {
        for mark in range {
            mark.suppressed = true;
        }
    }
}

/// What opening this element makes of the block it begins. `nav` is sticky:
/// everything inside the contents is the contents.
fn kind_for(name: &str, parent: BlockKind) -> BlockKind {
    if parent == BlockKind::Nav {
        return BlockKind::Nav;
    }
    match name {
        "nav" => BlockKind::Nav,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => BlockKind::Heading,
        "blockquote" => BlockKind::Quote,
        "pre" => BlockKind::Verse,
        "figcaption" | "caption" => BlockKind::Caption,
        _ => parent,
    }
}

fn is_emphatic(name: &str) -> bool {
    matches!(name, "em" | "i" | "strong" | "b" | "mark")
}

/// Elements that close themselves whether or not the book wrote the slash. One
/// of these pushed on the stack and never popped would carry its context to the
/// end of the chapter.
fn is_void(name: &str) -> bool {
    #[rustfmt::skip]
    const VOID: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr",
    ];
    VOID.contains(&name)
}

/// `text_of`'s rule, restated: everything not listed here is inline, including
/// elements nobody has heard of.
fn breaks_text(name: &str) -> bool {
    #[rustfmt::skip]
    const BLOCK: [&str; 40] = [
        "address", "article", "aside", "blockquote", "br", "caption", "col", "colgroup", "dd",
        "details", "div", "dl", "dt", "figcaption", "figure", "footer", "form", "h1", "h2", "h3",
        "h4", "h5", "h6", "header", "hr", "li", "main", "nav", "ol", "p", "pre", "section",
        "summary", "table", "tbody", "td", "tfoot", "th", "thead", "tr",
    ];
    BLOCK.iter().any(|b| name.eq_ignore_ascii_case(b))
}

fn dropped_with_content(name: &str) -> bool {
    const DROPPED: [&str; 12] = [
        "script", "style", "head", "title", "template", "noscript", "svg", "math", "canvas",
        "select", "textarea", "button",
    ];
    DROPPED.iter().any(|t| name.eq_ignore_ascii_case(t))
}

/// A run of text, decoded and with its whitespace collapsed, exactly as
/// `text_of` would leave it. Leading and trailing space is gone, which is what
/// [`starts_space`] and [`ends_space`] are for.
fn decode_run(raw: &str) -> String {
    text_of(raw)
}

fn starts_space(raw: &str) -> bool {
    match raw.chars().next() {
        Some(ch) if is_ascii_space(ch) => true,
        Some('&') => entity_space(raw),
        _ => false,
    }
}

fn ends_space(raw: &str) -> bool {
    match raw.chars().next_back() {
        Some(ch) if is_ascii_space(ch) => true,
        Some(';') => raw
            .rfind('&')
            .map(|at| entity_space(&raw[at..]))
            .unwrap_or(false),
        _ => false,
    }
}

fn is_ascii_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{0C}')
}

/// Whether a reference at the start of `raw` resolves to a character `text_of`
/// treats as whitespace. Only the numeric forms can: no named reference in the
/// tables stands for a space, and `&nbsp;` is deliberately not one.
fn entity_space(raw: &str) -> bool {
    let Some(body) = raw.strip_prefix("&#") else {
        return false;
    };
    let Some(end) = body.find(';') else {
        return false;
    };
    let digits = &body[..end];
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => digits.parse::<u32>().ok(),
    };
    matches!(code, Some(9 | 10 | 12 | 13 | 32))
}

/* ---- A tag scanner, the same one sanitize uses -------------------------- */

enum Tok<'a> {
    Text(&'a str),
    Open {
        name: &'a str,
        attrs: &'a str,
        self_closing: bool,
    },
    Close {
        name: &'a str,
    },
    /// A comment, doctype or processing instruction: not text.
    Other,
}

/// A scanner, not a parser: it never builds a tree and never corrects nesting,
/// because the thing it has to agree with does not either.
struct Scan<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Scan<'a> {
    fn new(src: &'a str) -> Self {
        Scan { src, pos: 0 }
    }
}

impl<'a> Iterator for Scan<'a> {
    type Item = Tok<'a>;

    fn next(&mut self) -> Option<Tok<'a>> {
        let rest = self.src.get(self.pos..)?;
        if rest.is_empty() {
            return None;
        }
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            self.pos += end;
            return Some(Tok::Text(&rest[..end]));
        }
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").map_or(rest.len(), |i| i + 7);
            self.pos += end;
            return Some(Tok::Other);
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest.find('>').map_or(rest.len(), |i| i + 1);
            self.pos += end;
            return Some(Tok::Other);
        }

        let closing = rest.starts_with("</");
        let name_at = if closing { 2 } else { 1 };
        let starts_name = rest
            .as_bytes()
            .get(name_at)
            .is_some_and(u8::is_ascii_alphabetic);
        if !starts_name {
            self.pos += 1;
            return Some(Tok::Text(&rest[..1]));
        }

        let gt = tag_end(rest);
        let end = (gt + 1).min(rest.len());
        let body = rest.get(name_at..gt).unwrap_or("");
        let name_len = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let name = &body[..name_len];
        let attrs = &body[name_len..];
        self.pos += end;

        if closing {
            Some(Tok::Close { name })
        } else {
            Some(Tok::Open {
                name,
                attrs,
                self_closing: attrs.trim_end().ends_with('/'),
            })
        }
    }
}

fn tag_end(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut quote = 0u8;
    for (i, &byte) in bytes.iter().enumerate().skip(1) {
        if quote != 0 {
            if byte == quote {
                quote = 0;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = byte;
        } else if byte == b'>' {
            return i;
        }
    }
    bytes.len()
}

/// One attribute's value, with any references in it resolved. Values are read
/// rarely enough — `lang`, `id`, `href` — that decoding through `text_of` is
/// cheaper than another entity table to keep in step.
fn attribute(attrs: &str, want: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = attrs.get(start..i).unwrap_or("");
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = "";
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let from = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = attrs.get(from..i).unwrap_or("");
                i += 1;
            } else {
                let from = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = attrs.get(from..i).unwrap_or("");
            }
        }
        if name.eq_ignore_ascii_case(want) {
            let value = value.trim();
            if value.contains('&') {
                return Some(text_of(value));
            }
            return Some(value.to_string());
        }
    }
    None
}

/* ---- Which language a span is in ---------------------------------------- */

/// Scripts that name a language on their own. Latin does not: too many
/// languages are written in it, so a Latin run is placed by its own words.
const CYRILLIC: u8 = 0;
const GREEK: u8 = 1;
const HEBREW: u8 = 2;
const ARABIC: u8 = 3;
const KANA: u8 = 4;
const HANGUL: u8 = 5;
const HAN: u8 = 6;
const LATIN: u8 = 7;

const SCRIPTS: [(&str, u8); 8] = [
    ("ru", CYRILLIC),
    ("el", GREEK),
    ("he", HEBREW),
    ("ar", ARABIC),
    ("ja", KANA),
    ("ko", HANGUL),
    ("zh", HAN),
    ("en", LATIN),
];

fn script_of(ch: char) -> Option<u8> {
    Some(match ch as u32 {
        0x0041..=0x005A | 0x0061..=0x007A | 0x00C0..=0x024F | 0x1E00..=0x1EFF => LATIN,
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => CYRILLIC,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => GREEK,
        0x0590..=0x05FF => HEBREW,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF => ARABIC,
        0x3040..=0x30FF | 0x31F0..=0x31FF => KANA,
        0x1100..=0x11FF | 0xA960..=0xA97F | 0xAC00..=0xD7AF => HANGUL,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => HAN,
        _ => return None,
    })
}

/// The script a language tag is normally written in.
fn script_for_tag(tag: &str) -> u8 {
    let primary = tag.split('-').next().unwrap_or("");
    match primary {
        "ru" | "uk" | "be" | "bg" | "sr" | "mk" | "kk" | "mn" => CYRILLIC,
        "el" => GREEK,
        "he" | "yi" => HEBREW,
        "ar" | "fa" | "ur" | "ps" => ARABIC,
        "ja" => KANA,
        "ko" => HANGUL,
        "zh" => HAN,
        _ => LATIN,
    }
}

fn tag_for_script(script: u8) -> &'static str {
    SCRIPTS
        .iter()
        .find(|(_, id)| *id == script)
        .map_or("en", |(tag, _)| *tag)
}

/// Words and letters that place a Latin run. Enough to tell the French in a
/// Russian novel from the German in it, which is what books actually contain;
/// not a language identifier, and it does not pretend to be one.
const LATIN_HINTS: [(&str, &[&str], &[char]); 6] = [
    (
        "fr",
        &[
            "le", "la", "les", "des", "du", "une", "un", "est", "et", "que", "qui", "dans", "pour",
            "vous", "nous", "je", "il", "elle", "ne", "pas", "plus", "mais", "avec", "sur",
            "comme", "tout", "bien", "mon", "ma", "monsieur", "madame", "cest", "trs",
        ],
        &['é', 'è', 'ê', 'à', 'ç', 'ô', 'û', 'î', 'œ', 'ù'],
    ),
    (
        "de",
        &[
            "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "mit", "sich", "auch",
            "sie", "wir", "ich", "zu", "von", "den", "dem", "aber", "aus", "noch", "wie",
        ],
        &['ä', 'ö', 'ü', 'ß'],
    ),
    (
        "es",
        &[
            "el", "los", "las", "que", "de", "es", "en", "una", "por", "con", "no", "se", "su",
            "para", "como", "pero", "más", "todo",
        ],
        &['ñ', '¿', '¡'],
    ),
    (
        "it",
        &[
            "il", "lo", "gli", "che", "di", "sono", "una", "per", "con", "non", "si", "questo",
            "come", "anche", "ma", "sul",
        ],
        &['à', 'è', 'ì', 'ò', 'ù'],
    ),
    (
        "la",
        &[
            "est", "et", "in", "non", "qui", "quod", "cum", "sed", "ad", "ut", "ex", "per", "sunt",
            "esse", "enim", "atque",
        ],
        &[],
    ),
    (
        "en",
        &[
            "the", "and", "of", "to", "in", "is", "it", "that", "was", "he", "she", "with", "for",
            "on", "as", "at", "but", "not", "his", "her",
        ],
        &[],
    ),
];

/// The language of a run written in `script`. For everything but Latin the
/// script settles it.
fn language_of_run(script: u8, run: &[char]) -> String {
    if script != LATIN {
        return tag_for_script(script).to_string();
    }
    let mut best = ("en", 0usize);
    for (tag, words, letters) in LATIN_HINTS {
        let mut points = 0usize;
        for word in words_of(run) {
            if words.contains(&word.as_str()) {
                points += 2;
            }
        }
        for ch in run {
            if letters.contains(&ch.to_lowercase().next().unwrap_or(*ch)) {
                points += 1;
            }
        }
        if points > best.1 {
            best = (tag, points);
        }
    }
    best.0.to_string()
}

fn words_of(run: &[char]) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for ch in run {
        if ch.is_alphabetic() {
            for lower in ch.to_lowercase() {
                word.push(lower);
            }
        } else if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// Give every character a language: the one the book stated, or the one its
/// script implies when a run is long enough to be a passage rather than a name.
///
/// The size test is what keeps a Russian page from being chopped up around
/// every "Times" and "Ford" in it. A proper noun in another alphabet is read by
/// the book's own voice, as a reader would read it; three words and a dozen
/// letters is a sentence, and gets its own.
fn mark_languages(flow: &mut Flow, doc: &str) {
    let doc_script = script_for_tag(doc);
    let mut assign: Vec<(usize, usize, String)> = Vec::new();

    for block in &flow.blocks {
        let mut i = block.start;
        while i < block.end {
            let stated = flow.mark.get(i).is_some_and(|m| m.stated);
            let ch = flow.text.get(i).copied().unwrap_or(' ');
            let Some(script) = script_of(ch) else {
                i += 1;
                continue;
            };
            if stated || script == doc_script {
                i += 1;
                continue;
            }
            let start = i;
            let mut end = i + 1;
            let mut j = i + 1;
            while j < block.end {
                if flow.mark.get(j).is_some_and(|m| m.stated) {
                    break;
                }
                let ch = flow.text.get(j).copied().unwrap_or(' ');
                match script_of(ch) {
                    Some(other) if other == script => {
                        end = j + 1;
                        j += 1;
                    }
                    Some(_) => break,
                    None if ch.is_alphabetic() => break,
                    None => j += 1,
                }
            }
            let run = flow.slice(start, end);
            if qualifies(run, script) {
                assign.push((start, end, language_of_run(script, run)));
            }
            i = end.max(i + 1);
        }
    }

    for (start, end, tag) in assign {
        let id = flow.lang_id(&tag);
        let end = end.min(flow.mark.len());
        if let Some(range) = flow.mark.get_mut(start..end) {
            for mark in range {
                mark.lang = id;
            }
        }
    }
}

/// Whether a run in another script is a passage rather than a borrowed name.
fn qualifies(run: &[char], script: u8) -> bool {
    let letters = run.iter().filter(|c| c.is_alphabetic()).count();
    if matches!(script, KANA | HANGUL | HAN) {
        // These scripts do not put spaces between words, so counting them
        // would ask for something that is never there.
        return letters >= 6;
    }
    letters >= 12 && words_of(run).len() >= 3
}

/// The language of the chapter itself: what the book said, else what the
/// chapter's own markup says, else the script it is written in.
fn document_language(html: &str, lang: &str) -> String {
    let tidy = tidy_tag(lang);
    if !tidy.is_empty() {
        return tidy;
    }
    for token in Scan::new(html) {
        if let Tok::Open { attrs, .. } = token {
            if let Some(tag) = attribute(attrs, "lang").or_else(|| attribute(attrs, "xml:lang")) {
                let tidy = tidy_tag(&tag);
                if !tidy.is_empty() {
                    return tidy;
                }
            }
        }
    }
    let text = text_of(html);
    let mut counts = [0usize; SCRIPTS.len()];
    for ch in text.chars() {
        if let Some(script) = script_of(ch) {
            if let Some(count) = counts.get_mut(script as usize) {
                *count += 1;
            }
        }
    }
    let best = counts
        .iter()
        .enumerate()
        .max_by_key(|(_, count)| **count)
        .filter(|(_, count)| **count > 0);
    match best {
        Some((script, _)) => tag_for_script(script as u8).to_string(),
        None => "en".to_string(),
    }
}

/// BCP-47 casing: the language lower, a script titled, a region upper. A book
/// that writes `RU_ru` means `ru-RU` and is read as meaning it.
fn tidy_tag(tag: &str) -> String {
    let tag = tag.trim().replace('_', "-");
    let mut out = String::with_capacity(tag.len());
    for (index, part) in tag.split('-').filter(|p| !p.is_empty()).enumerate() {
        if index > 0 {
            out.push('-');
        }
        let cased: String = if index == 0 {
            part.to_lowercase()
        } else if part.len() == 4 {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(chars.flat_map(char::to_lowercase))
                    .collect(),
                None => String::new(),
            }
        } else if part.len() <= 3 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            part.to_uppercase()
        } else {
            part.to_lowercase()
        };
        out.push_str(&cased);
    }
    out
}

/* ---- Footnotes ----------------------------------------------------------- */

/// Whether a run of text is a reference mark rather than words: `1`, `[12]`,
/// `*`, `†`.
fn is_marker_text(run: &[char]) -> bool {
    let mut trimmed: Vec<char> = run
        .iter()
        .copied()
        .skip_while(|c| c.is_whitespace())
        .collect();
    while trimmed.last().is_some_and(|c| c.is_whitespace()) {
        trimmed.pop();
    }
    if trimmed.is_empty() || trimmed.len() > 6 {
        return false;
    }
    let marks = ['*', '†', '‡', '§', '¶', '↑', '['];
    let allowed = ['[', ']', '(', ')', '.', ',', '-', '–', '—', ' '];
    let mut signal = false;
    for ch in &trimmed {
        if ch.is_ascii_digit() || marks.contains(ch) {
            signal = true;
            continue;
        }
        if !allowed.contains(ch) {
            return false;
        }
    }
    signal
}

/// Find the notes and the markers that call them.
///
/// A note is the target of a reference that comes *before* it. That ordering is
/// what tells a marker from the back-link inside the note pointing home: both
/// are short anchors into the same chapter, and only one of them points
/// forward. Nothing here follows a reference into another file — a note kept in
/// a separate document is that document's prose, and is read there.
fn mark_notes(flow: &mut Flow) {
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    for (id, block) in &flow.ids {
        by_id.entry(id.as_str()).or_insert(*block);
    }

    let mut calls: Vec<(usize, NoteCall)> = Vec::new();
    let mut suppressed: Vec<(usize, usize)> = Vec::new();
    for link in &flow.links {
        let marker = link.sup || is_marker_text(flow.slice(link.start, link.end));
        if !marker {
            continue;
        }
        suppressed.push((link.start, link.end));
        let Some(target) = by_id.get(link.target.as_str()).copied() else {
            continue;
        };
        if target <= link.block || target >= flow.blocks.len() {
            continue;
        }
        if flow
            .blocks
            .get(target)
            .is_some_and(|b| b.kind == BlockKind::Heading)
        {
            continue;
        }
        calls.push((
            target,
            NoteCall {
                block: link.block,
                at: link.start,
            },
        ));
    }

    for (start, end) in suppressed {
        suppress(flow, start, end);
    }
    for (target, call) in calls {
        if let Some(block) = flow.blocks.get_mut(target) {
            if block.note_for.is_none() {
                block.note_for = Some(call);
            }
        }
    }

    // A note opens with its own number, and the number is not the note.
    let leading: Vec<(usize, usize)> = flow
        .blocks
        .iter()
        .filter(|b| b.note_for.is_some())
        .filter_map(|b| {
            leading_marker(flow.slice(b.start, b.end)).map(|len| (b.start, b.start + len))
        })
        .collect();
    for (start, end) in leading {
        suppress(flow, start, end);
    }
}

/// The length of a reference mark standing at the head of a note, if there is
/// one: `1.`, `[3]`, `*`.
fn leading_marker(run: &[char]) -> Option<usize> {
    let mut end = 0;
    while end < run.len() && !run[end].is_whitespace() {
        end += 1;
        if end > 6 {
            return None;
        }
    }
    if end == 0 || end == run.len() {
        return None;
    }
    is_marker_text(&run[..end]).then_some(end + 1)
}

/* ---- What is not prose --------------------------------------------------- */

/// Mark the blocks a reading aloud steps over: a page number left in the text,
/// a running head repeating the title, the contents.
fn mark_furniture(flow: &mut Flow) {
    let headings: Vec<String> = flow
        .blocks
        .iter()
        .filter(|b| b.kind == BlockKind::Heading)
        .map(|b| plain(flow.slice(b.start, b.end)))
        .collect();

    let mut skip: Vec<bool> = flow
        .blocks
        .iter()
        .map(|block| {
            let run = flow.slice(block.start, block.end);
            if block.kind == BlockKind::Nav {
                return true;
            }
            if is_page_number(run, block.kind == BlockKind::Heading) {
                return true;
            }
            block.kind != BlockKind::Heading && run.len() <= 72 && headings.contains(&plain(run))
        })
        .collect();

    // The contents, when they arrive as a list or as a run of paragraphs that
    // are nothing but links: three in a row settles it.
    let linky: Vec<bool> = flow
        .blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let covered: usize = flow
                .links
                .iter()
                .filter(|l| l.block == index)
                .map(|l| l.end.saturating_sub(l.start))
                .sum();
            let length = block.end.saturating_sub(block.start);
            length > 0 && covered * 10 >= length * 6
        })
        .collect();

    let mut run_start = 0usize;
    for index in 0..=linky.len() {
        let inside = linky.get(index).copied().unwrap_or(false);
        if inside {
            continue;
        }
        if index.saturating_sub(run_start) >= 3 {
            for it in run_start..index {
                if let Some(flag) = skip.get_mut(it) {
                    *flag = true;
                }
            }
        }
        run_start = index + 1;
    }

    for (block, skip) in flow.blocks.iter_mut().zip(skip) {
        if skip {
            block.skip = true;
        }
    }
}

/// Text with case, punctuation and space taken out, for comparing a running
/// head with the heading it repeats.
fn plain(run: &[char]) -> String {
    run.iter()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Whether a block is a page number the typesetter left in the text: `147`,
/// `[147]`, `— 147 —`, `p. 147`, `стр. 147`, or a front-matter folio in roman.
///
/// A heading is never one. Whole novels number their chapters `1`, `2`, `3` and
/// nothing else, and a chapter that loses its number has lost its heading.
fn is_page_number(run: &[char], heading: bool) -> bool {
    if heading {
        return false;
    }
    let text: String = run.iter().collect();
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 20 {
        return false;
    }
    let stripped: String = text
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '[' | ']' | '(' | ')' | '-' | '–' | '—' | '.' | '·' | ' ' | '\u{A0}'
            )
        })
        .collect();
    if stripped.is_empty() {
        return false;
    }
    let lower = stripped.to_lowercase();
    let word: String = lower.chars().take_while(|c| c.is_alphabetic()).collect();
    let figures = lower.get(word.len()..).unwrap_or("");
    if !figures.is_empty() {
        return is_page_word(&word) && figures.chars().all(|c| c.is_ascii_digit());
    }
    // A folio in roman numerals, and only in the case a folio is set in: a
    // section numbered `XIV` is not one, and neither is a word that happens to
    // be spellable in numerals.
    stripped == lower && word.chars().count() >= 2 && roman_value(&word).is_some()
}

fn is_page_word(word: &str) -> bool {
    matches!(word, "" | "p" | "pp" | "page" | "s" | "seite" | "с" | "стр")
}

/* ---- Sentences ----------------------------------------------------------- */

const TERMINATORS: [char; 9] = ['.', '!', '?', '…', '‽', '。', '！', '？', '؟'];
/// Full-width stops stand alone: these scripts do not space their words, so
/// nothing follows to confirm the boundary.
const WIDE: [char; 3] = ['。', '！', '？'];
/// Marks belonging to the sentence that ended before them.
const CLOSERS: [char; 10] = ['"', '\'', '»', '”', '’', '›', ')', ']', '」', '』'];
/// Where a sentence too long for one breath may be cut.
const LESSER: [char; 5] = [';', ':', ',', '—', '–'];
/// Past this many characters an utterance pauses badly and reports its
/// boundaries late, so it is cut at a lesser mark.
const LONGEST: usize = 360;

/// Words ending in a stop that does not end a sentence. Russian abbreviations
/// end in one as often as English ones do, and a book sets them with a space
/// inside — `т. е.` — where each half is one letter and is caught by the
/// initials rule.
#[rustfmt::skip]
const ABBREVIATIONS: [&str; 61] = [
    "mr", "mrs", "ms", "dr", "prof", "st", "sr", "jr", "rev", "hon", "capt", "gen", "col",
    "lt", "sgt", "vs", "etc", "cf", "ca", "approx", "no", "vol", "ch", "chap", "pp", "fig",
    "ed", "eds", "trans", "ibid", "op", "cit", "al", "inc", "ltd", "co", "jan", "feb", "mar",
    "apr", "jun", "jul", "aug", "sept", "sep", "oct", "nov", "dec",
    "гг", "стр", "рис", "изд", "им", "св", "тыс", "млн", "руб", "проф", "акад", "нач", "др",
];

fn sentences(text: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = from;
    let mut at = from;
    while at < to {
        let ch = text.get(at).copied().unwrap_or(' ');
        if TERMINATORS.contains(&ch) && ends_sentence(text, at, to) {
            let mut after = at + 1;
            while after < to {
                let next = text.get(after).copied().unwrap_or(' ');
                if TERMINATORS.contains(&next) || CLOSERS.contains(&next) {
                    after += 1;
                } else {
                    break;
                }
            }
            out.push((start, after));
            start = after;
            at = after;
            continue;
        }
        if at - start >= LONGEST {
            let cut = late_cut(text, start, at);
            out.push((start, cut));
            start = cut;
            at = cut;
            continue;
        }
        at += 1;
    }
    if start < to {
        out.push((start, to));
    }
    out
}

/// Whether the mark at `at` ends a sentence, rather than standing for an
/// initial, an abbreviation, a decimal point or the close of a line of
/// dialogue that its attribution follows.
fn ends_sentence(text: &[char], at: usize, to: usize) -> bool {
    let mark = text.get(at).copied().unwrap_or(' ');
    let wide = WIDE.contains(&mark);
    let mut after = at + 1;
    while after < to {
        let next = text.get(after).copied().unwrap_or(' ');
        if TERMINATORS.contains(&next) || CLOSERS.contains(&next) {
            after += 1;
        } else {
            break;
        }
    }
    if wide {
        return true;
    }
    // Nothing may be attached to the mark: "3.5" and "e.g" are not endings.
    if after < to && !text.get(after).copied().unwrap_or(' ').is_whitespace() {
        return false;
    }

    if mark == '.' {
        let mut head = at;
        while head > 0 && text.get(head - 1).is_some_and(|c| c.is_alphanumeric()) {
            head -= 1;
        }
        let word: String = text
            .get(head..at)
            .unwrap_or(&[])
            .iter()
            .flat_map(|c| c.to_lowercase())
            .collect();
        // "J. R. R." and "Mr. Bennet" carry on; so does "1.5".
        if word.chars().count() <= 1 {
            return false;
        }
        if ABBREVIATIONS.contains(&word.as_str()) {
            return false;
        }
    }

    for index in after..to {
        let ch = text.get(index).copied().unwrap_or(' ');
        if ch.is_whitespace() {
            continue;
        }
        if !ch.is_alphanumeric() {
            return true;
        }
        // A lower-case word after the stop is a continuation: the attribution
        // following a line of dialogue, or a stop that ended nothing. A script
        // without case has no such signal, and it has ended.
        return !ch.is_lowercase();
    }
    true
}

fn late_cut(text: &[char], start: usize, limit: usize) -> usize {
    let floor = start + LONGEST / 3;
    for index in (floor + 1..=limit).rev() {
        if text.get(index - 1).is_some_and(|c| LESSER.contains(c)) {
            return index;
        }
    }
    for index in (floor + 1..=limit).rev() {
        if text.get(index - 1).is_some_and(|c| c.is_whitespace()) {
            return index;
        }
    }
    limit
}

/* ---- Dialogue ------------------------------------------------------------ */

/// Where speech is, in either convention a book might use it.
///
/// Paired quotes — `"…"`, `«…»`, `„…“` — are read as they are written, and a
/// quotation that opens in one paragraph and closes in another is speech to the
/// end of the paragraph, which is the convention it is written under. A line
/// that opens with a dash is Russian dialogue: what follows is speech until a
/// spaced dash hands the line back to the narrator, and the next spaced dash
/// hands it to the speaker again.
fn speech_spans(text: &[char], block: &Block) -> Vec<(usize, usize)> {
    let mut out = paired_spans(text, block.start, block.end);
    // The comma after a closing quotation mark belongs to the speech, not to
    // the attribution: «Да», — сказал он.
    for (_, end) in &mut out {
        while *end < block.end
            && text
                .get(*end)
                .is_some_and(|c| matches!(c, ',' | '.' | ';' | ':' | '!' | '?'))
        {
            *end += 1;
        }
    }
    let mut edges = vec![block.start];
    edges.extend(
        block
            .lines
            .iter()
            .copied()
            .filter(|at| *at > block.start && *at < block.end),
    );
    edges.push(block.end);
    for pair in edges.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        out.extend(dash_spans(text, from, to));
    }
    out.sort_by_key(|(start, _)| *start);
    out
}

fn paired_spans(text: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<(usize, char)> = None;
    for index in from..to {
        let ch = text.get(index).copied().unwrap_or(' ');
        if let Some((start, closer)) = open {
            if ch == closer {
                out.push((start, index + 1));
                open = None;
            }
            continue;
        }
        // A straight quote is its own closer, which is exactly why books that
        // can afford the other marks use them.
        open = match ch {
            '«' => Some((index, '»')),
            '“' => Some((index, '”')),
            '„' => Some((index, '“')),
            '"' => Some((index, '"')),
            _ => None,
        };
    }
    if let Some((start, _)) = open {
        out.push((start, to));
    }
    out.retain(|(start, end)| end > start);
    out.sort_by_key(|(start, _)| *start);
    out
}

fn dash_spans(text: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut at = from;
    while at < to && text.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    let opens = text
        .get(at)
        .is_some_and(|c| matches!(c, '—' | '–' | '―' | '‒'));
    if !opens {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut speech = true;
    let mut start = at;
    let mut index = at + 1;
    while index < to {
        let ch = text.get(index).copied().unwrap_or(' ');
        let dash = matches!(ch, '—' | '–' | '―' | '‒');
        let spaced = index > from
            && text.get(index - 1).is_some_and(|c| c.is_whitespace())
            && text.get(index + 1).is_none_or(|c| c.is_whitespace());
        if dash && spaced {
            if speech {
                out.push((start, index));
            }
            speech = !speech;
            start = index;
        }
        index += 1;
    }
    if speech && start < to {
        out.push((start, to));
    }
    out.retain(|(start, end)| end > start);
    out
}

/* ---- Speakable text ------------------------------------------------------ */

/// The characters of a span as a voice should receive them: the marks that are
/// not speech taken out, the spacing normal, and the abbreviations a
/// synthesiser would spell out expanded.
///
/// Only what the score itself has to know is done here. The abbreviation table
/// is the splitter's own — a stop that does not end a sentence has to be
/// recognised before the sentence can be cut — and the numeral after "Chapter"
/// is the one expansion that changes how a heading is heard. Everything
/// further is the business of [`mod@crate::narrate::speakable`], which is handed
/// this string.
fn spoken(flow: &Flow, start: usize, end: usize, kind: UtteranceKind) -> String {
    let mut raw = String::new();
    for index in start..end.min(flow.text.len()) {
        if flow.mark.get(index).is_some_and(|m| m.suppressed) {
            continue;
        }
        let ch = flow.text.get(index).copied().unwrap_or(' ');
        match ch {
            '\u{A0}' | '\u{202F}' | '\u{2009}' => raw.push(' '),
            '\u{AD}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' => {}
            _ => raw.push(ch),
        }
    }
    let mut words: Vec<String> = raw.split_whitespace().map(str::to_string).collect();
    strip_dash(&mut words);
    let mut words = expand(words);
    if kind == UtteranceKind::Heading {
        for word in &mut words {
            *word = unshout(word);
        }
    }
    let out = words.join(" ");
    if out.chars().any(char::is_alphanumeric) {
        out
    } else {
        String::new()
    }
}

/// The dash that opens a line of dialogue is punctuation for the eye. Spoken,
/// it is either nothing or the word "dash", and the pause already says what it
/// says.
fn strip_dash(words: &mut Vec<String>) {
    let leading = words.first().is_some_and(|word| {
        word.chars()
            .all(|c| matches!(c, '—' | '–' | '―' | '‒' | '-'))
    });
    if leading && words.len() > 1 {
        words.remove(0);
    } else if let Some(first) = words.first_mut() {
        let trimmed = first.trim_start_matches(['—', '–', '―', '‒']);
        if trimmed.chars().any(char::is_alphanumeric) {
            *first = trimmed.to_string();
        }
    }
}

/// Abbreviations a voice reads as letters, and the words they stand for. Only
/// the ones a book uses in front of a figure are expanded, because that is the
/// case where the abbreviation is unambiguous: "Ch. XIV" is a chapter, "No. 3"
/// is a number, and "ch" on its own is left alone.
const EXPANSIONS: [(&str, &str); 10] = [
    ("ch.", "chapter"),
    ("chap.", "chapter"),
    ("vol.", "volume"),
    ("bk.", "book"),
    ("pt.", "part"),
    ("sec.", "section"),
    ("fig.", "figure"),
    ("no.", "number"),
    ("pp.", "pages"),
    ("p.", "page"),
];

/// Words that a roman numeral follows. Reading "Chapter XIV" as letters is the
/// single most audible thing a narrator can get wrong, and reading a lone "I"
/// as "1" is the second, so the numeral is only converted after one of these.
const COUNTED: [&str; 15] = [
    "chapter",
    "part",
    "book",
    "volume",
    "act",
    "scene",
    "canto",
    "section",
    "глава",
    "главе",
    "часть",
    "книга",
    "том",
    "акт",
    "сцена",
];

/// Russian abbreviations that stand for a fixed phrase, whatever the sentence
/// around them is doing. Nothing that inflects is expanded: a wrong ending is
/// worse than an abbreviation.
fn expand(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut index = 0usize;
    while index < words.len() {
        let word = words[index].as_str();
        let lower = word.to_lowercase();
        let next = words.get(index + 1).map(|w| w.to_lowercase());

        if lower == "т." {
            match next.as_deref() {
                Some("е.") => {
                    out.push("то".into());
                    out.push("есть".into());
                    index += 2;
                    continue;
                }
                Some("к.") => {
                    out.push("так".into());
                    out.push("как".into());
                    index += 2;
                    continue;
                }
                Some("д.") => {
                    out.push("так".into());
                    out.push("далее".into());
                    index += 2;
                    continue;
                }
                Some("п.") => {
                    out.push("тому".into());
                    out.push("подобное".into());
                    index += 2;
                    continue;
                }
                _ => {}
            }
        }
        let mut said = word.to_string();
        if let Some((_, full)) = EXPANSIONS.iter().find(|(short, _)| *short == lower) {
            let counted = next.as_deref().is_some_and(|word| {
                word.chars().next().is_some_and(|c| c.is_ascii_digit())
                    || roman_value(word.trim_end_matches(['.', ',', ';', ':'])).is_some()
            });
            if counted {
                said = match word.chars().next() {
                    Some(first) if first.is_uppercase() => capitalise(full),
                    _ => full.to_string(),
                };
            }
        }
        let counts = COUNTED.contains(&said.to_lowercase().trim_end_matches(['.', ',']));
        out.push(said);
        if counts {
            if let Some(next) = words.get(index + 1) {
                let tail: String = next
                    .chars()
                    .rev()
                    .take_while(|c| matches!(c, '.' | ',' | ':' | ';' | ')'))
                    .collect();
                let tail: String = tail.chars().rev().collect();
                let head = next.get(..next.len() - tail.len()).unwrap_or("");
                if let Some(value) = roman_value(head) {
                    out.push(format!("{value}{tail}"));
                    index += 2;
                    continue;
                }
            }
        }
        index += 1;
    }
    out
}

fn capitalise(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A heading set in capitals is a typographic instruction, not an acronym, and
/// several synthesisers read it letter by letter. Words of three letters or
/// fewer are left alone: those are the real acronyms.
fn unshout(word: &str) -> String {
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    let shouting = letters >= 4
        && word
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase);
    if !shouting {
        return word.to_string();
    }
    let mut out = String::with_capacity(word.len());
    let mut first = true;
    for ch in word.chars() {
        if ch.is_alphabetic() && !first {
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
            if ch.is_alphabetic() {
                first = false;
            }
        }
    }
    out
}

/// The value of a roman numeral, but only when the numeral is written the way
/// the number is written: `MIV` is 1004 and `IIII` is nothing, which keeps
/// ordinary words out of the arithmetic.
fn roman_value(token: &str) -> Option<u32> {
    if token.is_empty() || token.chars().count() > 15 {
        return None;
    }
    let upper = token.to_uppercase();
    let mut total = 0u32;
    let mut previous = 0u32;
    for ch in upper.chars().rev() {
        let value = match ch {
            'I' => 1,
            'V' => 5,
            'X' => 10,
            'L' => 50,
            'C' => 100,
            'D' => 500,
            'M' => 1000,
            _ => return None,
        };
        if value < previous {
            total -= value;
        } else {
            total += value;
            previous = value;
        }
    }
    (total > 0 && roman_of(total) == upper).then_some(total)
}

fn roman_of(mut value: u32) -> String {
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (amount, sign) in PARTS {
        while value >= amount {
            out.push_str(sign);
            value -= amount;
        }
    }
    out
}

/* ---- Assembly ------------------------------------------------------------ */

/// The silence after an utterance, before the reader's own figures are put to
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    None,
    Sentence,
    Paragraph,
    Section,
}

impl Gap {
    fn ms(self, opts: &ScoreOptions) -> u32 {
        match self {
            Gap::None => 0,
            Gap::Sentence => opts.sentence,
            Gap::Paragraph => opts.paragraph,
            Gap::Section => opts.section,
        }
    }
}

#[derive(Debug, Clone)]
struct Piece {
    text: String,
    lang: String,
    start: usize,
    end: usize,
    emphasis: bool,
    kind: UtteranceKind,
    gap: Gap,
    /// This piece begins a block that wants silence before it: a heading, or a
    /// block after a scene rule.
    section_before: bool,
}

fn assemble(flow: &Flow, opts: &ScoreOptions) -> Vec<Utterance> {
    let mut per_block: Vec<Vec<Piece>> = Vec::with_capacity(flow.blocks.len());
    for block in &flow.blocks {
        let skipped = block.skip
            || (block.kind == BlockKind::Caption && !opts.captions)
            || (block.note_for.is_some() && opts.footnotes == FootnoteSpeech::Skip);
        per_block.push(if skipped {
            Vec::new()
        } else {
            block_pieces(flow, block)
        });
    }

    let mut out: Vec<Piece> = Vec::new();
    for (index, block) in flow.blocks.iter().enumerate() {
        if block.note_for.is_some() {
            continue;
        }
        let pieces = per_block.get(index).cloned().unwrap_or_default();
        let notes: Vec<usize> = flow
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, note)| note.note_for.is_some_and(|call| call.block == index))
            .map(|(at, _)| at)
            .collect();

        match opts.footnotes {
            FootnoteSpeech::Skip => out.extend(pieces),
            FootnoteSpeech::After => {
                out.extend(pieces);
                for note in notes {
                    let mut said = per_block.get(note).cloned().unwrap_or_default();
                    if let Some(last) = said.last_mut() {
                        last.gap = last.gap.max(Gap::Paragraph);
                    }
                    if let Some(before) = out.last_mut() {
                        before.gap = before.gap.max(Gap::Paragraph);
                    }
                    out.extend(said);
                }
            }
            FootnoteSpeech::Inline => {
                let mut pieces = pieces;
                for note in notes.into_iter().rev() {
                    let at = flow
                        .blocks
                        .get(note)
                        .and_then(|b| b.note_for)
                        .map_or(0, |call| call.at);
                    let mut said = per_block.get(note).cloned().unwrap_or_default();
                    if said.is_empty() {
                        continue;
                    }
                    if let Some(last) = said.last_mut() {
                        last.gap = last.gap.max(Gap::Sentence);
                    }
                    let mut position = pieces
                        .iter()
                        .position(|p| p.end > at)
                        .unwrap_or(pieces.len());
                    if position < pieces.len() {
                        position += 1;
                    }
                    if let Some(before) = position.checked_sub(1).and_then(|i| pieces.get_mut(i)) {
                        before.gap = before.gap.max(Gap::Sentence);
                    }
                    let tail = pieces.split_off(position.min(pieces.len()));
                    pieces.extend(said);
                    pieces.extend(tail);
                }
                out.extend(pieces);
            }
        }
    }

    // A heading takes the section pause before it as well as after; so does a
    // block that follows a scene rule.
    for index in 1..out.len() {
        let wants = out.get(index).is_some_and(|piece| piece.section_before);
        if wants {
            if let Some(before) = out.get_mut(index - 1) {
                before.gap = before.gap.max(Gap::Section);
            }
        }
    }
    if let Some(last) = out.last_mut() {
        last.gap = last.gap.max(Gap::Section);
    }

    out.into_iter()
        .map(|piece| Utterance {
            text: piece.text,
            lang: piece.lang,
            start: piece.start,
            end: piece.end,
            emphasis: piece.emphasis,
            kind: piece.kind,
            pause_after_ms: piece.gap.ms(opts),
        })
        .collect()
}

/// One block, cut into what a voice can hold.
fn block_pieces(flow: &Flow, block: &Block) -> Vec<Piece> {
    let verse = is_verse(flow, block);
    let kind = match (block.note_for.is_some(), block.kind) {
        (true, _) => UtteranceKind::Footnote,
        (_, BlockKind::Heading) => UtteranceKind::Heading,
        (_, BlockKind::Caption) => UtteranceKind::Caption,
        _ if verse => UtteranceKind::Verse,
        (_, BlockKind::Quote) => UtteranceKind::Quote,
        (_, BlockKind::Verse) => UtteranceKind::Verse,
        (_, BlockKind::Nav) | (_, BlockKind::Prose) => UtteranceKind::Prose,
    };
    let speech = speech_spans(&flow.text, block);

    // The units a block is read in: lines, if it is verse or has hard breaks;
    // sentences otherwise.
    let mut units: Vec<(usize, usize, Gap)> = Vec::new();
    let mut edges = vec![block.start];
    edges.extend(
        block
            .lines
            .iter()
            .copied()
            .filter(|at| *at > block.start && *at < block.end),
    );
    edges.push(block.end);
    for pair in edges.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        // A line the poet ended is a line, whatever punctuation it carries. A
        // `<pre>` with no hard breaks in it has no lines to keep — `text_of`
        // collapses its whitespace like anything else — so it is read as
        // sentences and only its register is verse.
        if verse && !block.lines.is_empty() {
            units.push((from, to, Gap::Sentence));
            continue;
        }
        for (start, end) in sentences(&flow.text, from, to) {
            let final_stop = flow
                .text
                .get(..end)
                .and_then(|run| run.iter().rev().find(|c| !c.is_whitespace()))
                .is_some_and(|c| TERMINATORS.contains(c) || CLOSERS.contains(c));
            units.push((
                start,
                end,
                if final_stop { Gap::Sentence } else { Gap::None },
            ));
        }
    }
    if let Some(last) = units.last_mut() {
        last.2 = if kind == UtteranceKind::Heading {
            Gap::Section
        } else {
            Gap::Paragraph
        };
    }

    let mut out: Vec<Piece> = Vec::new();
    for (from, to, gap) in units {
        let parts = split_speech(from, to, &speech);
        let count = parts.len();
        for (at, (start, end, quoted)) in parts.into_iter().enumerate() {
            let last = at + 1 == count;
            let inner = if last { gap } else { Gap::Sentence };
            let part_kind = if quoted && kind == UtteranceKind::Prose {
                UtteranceKind::Quote
            } else {
                kind
            };
            emit(flow, start, end, part_kind, inner, &mut out);
        }
    }
    if let Some(first) = out.first_mut() {
        first.section_before = block.rule_before || kind == UtteranceKind::Heading;
    }
    out
}

/// Cut a unit where speech begins and ends, so a pause falls before the
/// attribution rather than in the middle of it.
fn split_speech(from: usize, to: usize, speech: &[(usize, usize)]) -> Vec<(usize, usize, bool)> {
    let mut cuts: Vec<usize> = vec![from, to];
    for (start, end) in speech {
        if *start > from && *start < to {
            cuts.push(*start);
        }
        if *end > from && *end < to {
            cuts.push(*end);
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Vec::new();
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let quoted = speech.iter().any(|(a, b)| *a <= start && *b >= end);
        out.push((start, end, quoted));
    }
    if out.is_empty() {
        out.push((from, to, false));
    }
    out
}

/// Cut a run into its languages, trim it to the words in it, and put it down —
/// unless nothing is left, in which case a voice has nothing to say and is not
/// asked to say it.
fn emit(flow: &Flow, from: usize, to: usize, kind: UtteranceKind, gap: Gap, out: &mut Vec<Piece>) {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start = from;
    for index in from..to {
        let here = flow.mark.get(index).map(|m| m.lang);
        let before = flow.mark.get(start).map(|m| m.lang);
        if index > start && here != before {
            spans.push((start, index));
            start = index;
        }
    }
    if start < to {
        spans.push((start, to));
    }

    let count = spans.len();
    for (at, (start, end)) in spans.into_iter().enumerate() {
        let (start, end) = trim(flow, start, end);
        if end <= start {
            continue;
        }
        let text = spoken(flow, start, end, kind);
        if text.trim().is_empty() {
            continue;
        }
        let letters = (start..end)
            .filter(|i| flow.text.get(*i).is_some_and(|c| c.is_alphanumeric()))
            .count();
        let emphatic = (start..end)
            .filter(|i| {
                flow.text.get(*i).is_some_and(|c| c.is_alphanumeric())
                    && flow.mark.get(*i).is_some_and(|m| m.emphasis)
            })
            .count();
        let lang = flow.mark.get(start).map(|m| m.lang).unwrap_or_default();
        out.push(Piece {
            text,
            lang: flow.lang_of(lang).to_string(),
            start,
            end,
            emphasis: letters > 0 && emphatic * 5 >= letters * 3,
            kind,
            gap: if at + 1 == count { gap } else { Gap::None },
            section_before: false,
        });
    }
}

fn trim(flow: &Flow, from: usize, to: usize) -> (usize, usize) {
    let mut start = from;
    let mut end = to.min(flow.text.len());
    while start < end && flow.text.get(start).is_some_and(|c| c.is_whitespace()) {
        start += 1;
    }
    while end > start && flow.text.get(end - 1).is_some_and(|c| c.is_whitespace()) {
        end -= 1;
    }
    (start, end)
}

/// Whether a block is verse: a `<pre>`, or a block of hard-broken lines short
/// enough that the breaks are the poet's and not the window's.
fn is_verse(flow: &Flow, block: &Block) -> bool {
    if block.kind == BlockKind::Verse {
        return true;
    }
    if block.lines.is_empty() {
        return false;
    }
    let mut edges = vec![block.start];
    edges.extend(
        block
            .lines
            .iter()
            .copied()
            .filter(|at| *at > block.start && *at < block.end),
    );
    edges.push(block.end);
    edges
        .windows(2)
        .all(|pair| pair[1].saturating_sub(pair[0]) <= 70)
        && !flow.slice(block.start, block.end).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sanitize::{clean_fragment, text_of};

    const ALICE: &[u8] = include_bytes!("../../tests/fixtures/alice.epub");

    fn alice_chapter() -> String {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(ALICE)).expect("fixture is a zip");
        let mut file = zip
            .by_name("OEBPS/6260297267691793459_11-h-1.htm.html")
            .expect("fixture has chapter 1");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).expect("chapter reads");
        clean_fragment(&String::from_utf8_lossy(&bytes))
    }

    fn texts(utterances: &[Utterance]) -> Vec<&str> {
        utterances.iter().map(|u| u.text.as_str()).collect()
    }

    /// The offsets this module produces are counted into `text_of`, so the walk
    /// has to reproduce it character for character or every highlight in the
    /// product lands in the wrong place.
    #[test]
    fn the_walk_reproduces_text_of_exactly() {
        let chapter = alice_chapter();
        for html in [
            chapter.as_str(),
            "<p>a</p><p>b</p>",
            "<p>un<i>der</i>stand</p>",
            "<p>M.&nbsp;Dupont</p>",
            "<p>  hello   world  </p>",
            "<h1>T</h1><p>body</p>",
            "<p>a<!-- x -->b</p><script>var x = 1;</script><p>c</p>",
            "<p>caf&eacute; &amp; cr&egrave;me</p>",
            "<td>a</td><td>b</td>",
            "a<br>b",
            "<p>&#32;spaced&#32;</p><p>x</p>",
            "<ruby>漢<rt>かん</rt></ruby>字",
            "<p>Он <em>сказал</em>: «да».</p>",
        ] {
            let flow = walk(html, "en");
            let built: String = flow.text.iter().collect();
            assert_eq!(built, text_of(html), "walking {html:?}");
            assert_eq!(flow.text.len(), flow.mark.len());
        }
    }

    #[test]
    fn offsets_address_the_chapter_the_page_shows() {
        let chapter = alice_chapter();
        let text: Vec<char> = text_of(&chapter).chars().collect();
        let said = score(&chapter, "en", &ScoreOptions::default());
        assert!(
            said.len() > 20,
            "a chapter of Alice is more than {} utterances",
            said.len()
        );

        let mut previous = 0usize;
        for utterance in &said {
            assert!(utterance.start < utterance.end, "{utterance:?}");
            assert!(utterance.end <= text.len(), "{utterance:?}");
            assert!(
                utterance.start >= previous,
                "utterances run backwards: {utterance:?}"
            );
            previous = utterance.end;
            let run: String = text
                .get(utterance.start..utterance.end)
                .unwrap_or(&[])
                .iter()
                .collect();
            assert!(!run.trim().is_empty(), "{utterance:?} addresses nothing");
        }

        // One sentence, checked by hand: the offsets are the sentence's own.
        let opening = said
            .iter()
            .find(|u| u.text.starts_with("Alice was beginning"))
            .expect("the chapter opens with Alice");
        let run: String = text
            .get(opening.start..opening.end)
            .unwrap_or(&[])
            .iter()
            .collect();
        assert_eq!(run, opening.text);
        assert!(run.ends_with("in it,"), "{run:?}");
    }

    #[test]
    fn sentences_break_where_a_reader_would() {
        let cases: [(&str, &str, &[&str]); 10] = [
            (
                "<p>Mr. Bennet was odd. He liked it.</p>",
                "en",
                &["Mr. Bennet was odd.", "He liked it."],
            ),
            (
                "<p>J. R. R. Tolkien wrote it. Twice.</p>",
                "en",
                &["J. R. R. Tolkien wrote it.", "Twice."],
            ),
            (
                "<p>It cost 3.5 million. Really.</p>",
                "en",
                &["It cost 3.5 million.", "Really."],
            ),
            (
                "<p>He paused... then went on. Later he slept.</p>",
                "en",
                &["He paused... then went on.", "Later he slept."],
            ),
            (
                "<p>She waited… Nothing came.</p>",
                "en",
                &["She waited…", "Nothing came."],
            ),
            (
                "<p>Он был там, т. е. дома. Потом ушёл.</p>",
                "ru",
                &["Он был там, то есть дома.", "Потом ушёл."],
            ),
            (
                "<p>См. рис. 4 ниже. Затем далее.</p>",
                "ru",
                &["См. рис. 4 ниже.", "Затем далее."],
            ),
            (
                "<p>See fig. 3 below. Then turn.</p>",
                "en",
                &["See figure 3 below.", "Then turn."],
            ),
            ("<p>他说。好。</p>", "zh", &["他说。", "好。"]),
            (
                "<p>Ch. XIV begins here. It ends there.</p>",
                "en",
                &["Chapter 14 begins here.", "It ends there."],
            ),
        ];
        for (html, lang, want) in cases {
            let said = score(html, lang, &ScoreOptions::default());
            assert_eq!(texts(&said), want, "splitting {html:?}");
        }
    }

    #[test]
    fn pauses_fall_where_the_sense_does() {
        let opts = ScoreOptions::default();
        let said = score(
            "<h2>The Fall</h2><p>One. Two.</p><p>Three.</p>",
            "en",
            &opts,
        );
        assert_eq!(texts(&said), ["The Fall", "One.", "Two.", "Three."]);
        assert_eq!(said[0].kind, UtteranceKind::Heading);
        assert_eq!(said[0].pause_after_ms, opts.section);
        assert_eq!(said[1].pause_after_ms, opts.sentence);
        assert_eq!(said[2].pause_after_ms, opts.paragraph);
        // The last thing in a chapter is followed by the section's own silence.
        assert_eq!(said[3].pause_after_ms, opts.section);

        // A heading takes the section pause before it as well.
        let said = score("<p>Before.</p><h2>After</h2><p>x y.</p>", "en", &opts);
        assert_eq!(said[0].pause_after_ms, opts.section);
        assert_eq!(said[1].pause_after_ms, opts.section);

        // A verse line is short; the stanza is not.
        let said = score(
            "<p>Twinkle, twinkle, little star,<br>How I wonder what you are.</p><p>Prose again.</p>",
            "en",
            &opts,
        );
        assert_eq!(said[0].kind, UtteranceKind::Verse);
        assert_eq!(said[0].text, "Twinkle, twinkle, little star,");
        assert_eq!(said[0].pause_after_ms, opts.sentence);
        assert_eq!(said[1].pause_after_ms, opts.paragraph);

        // A block with no hard breaks in it has no lines to keep.
        let said = score("<pre>One line. Another line.</pre>", "en", &opts);
        assert_eq!(texts(&said), ["One line.", "Another line."]);
        assert_eq!(said[0].kind, UtteranceKind::Verse);

        // The reader's own figures are the ones used.
        let mine = ScoreOptions {
            sentence: 10,
            paragraph: 20,
            section: 30,
            ..ScoreOptions::default()
        };
        let said = score("<p>One. Two.</p>", "en", &mine);
        assert_eq!(said[0].pause_after_ms, 10);
        assert_eq!(said[1].pause_after_ms, 30);
    }

    #[test]
    fn dialogue_is_found_in_both_conventions() {
        let opts = ScoreOptions::default();

        let said = score("<p>«Да, конечно», — сказал он тихо.</p>", "ru", &opts);
        assert_eq!(said[0].kind, UtteranceKind::Quote);
        assert_eq!(said[0].text, "«Да, конечно»,");
        assert_eq!(said[0].pause_after_ms, opts.sentence);
        assert_eq!(said[1].kind, UtteranceKind::Prose);
        assert!(said[1].text.starts_with("сказал"), "{:?}", said[1].text);

        let said = score("<p>&#8220;I know it,&#8221; she answered.</p>", "en", &opts);
        assert_eq!(said[0].kind, UtteranceKind::Quote);
        assert!(said[0].text.starts_with('\u{201C}'));
        assert_eq!(said[1].kind, UtteranceKind::Prose);
        assert!(said[1].text.starts_with("she answered"));

        // The em dash a Russian book opens a line with: speech, attribution,
        // speech again, and the dash itself is not read.
        let said = score(
            "<p>— Здравствуйте, — сказал он, — я вас ждал.</p>",
            "ru",
            &opts,
        );
        assert_eq!(said[0].kind, UtteranceKind::Quote);
        assert_eq!(said[0].text, "Здравствуйте,");
        assert_eq!(said[0].pause_after_ms, opts.sentence);
        assert_eq!(said[1].kind, UtteranceKind::Prose);
        assert_eq!(said[1].text, "сказал он,");
        assert_eq!(said[2].kind, UtteranceKind::Quote);
        assert_eq!(said[2].text, "я вас ждал.");

        // A blockquote is quoted speech however it was set.
        let said = score("<blockquote><p>Quoted.</p></blockquote>", "en", &opts);
        assert_eq!(said[0].kind, UtteranceKind::Quote);
    }

    #[test]
    fn a_footnote_is_skipped_read_after_or_read_in_place() {
        let html = "<p>The tea was cold<sup><a href=\"#n1\">1</a></sup> that morning. \
             It stayed cold.</p><p>Next paragraph.</p>\
             <p id=\"n1\">1. Or so she said.</p>";

        let skipped = score(
            html,
            "en",
            &ScoreOptions {
                footnotes: FootnoteSpeech::Skip,
                ..ScoreOptions::default()
            },
        );
        assert_eq!(
            texts(&skipped),
            [
                "The tea was cold that morning.",
                "It stayed cold.",
                "Next paragraph."
            ]
        );

        let after = score(
            html,
            "en",
            &ScoreOptions {
                footnotes: FootnoteSpeech::After,
                ..ScoreOptions::default()
            },
        );
        assert_eq!(
            texts(&after),
            [
                "The tea was cold that morning.",
                "It stayed cold.",
                "Or so she said.",
                "Next paragraph."
            ]
        );
        assert_eq!(after[2].kind, UtteranceKind::Footnote);
        // Introduced by nothing at all: the pause does the work.
        assert_eq!(after[1].pause_after_ms, ScoreOptions::default().paragraph);

        let inline = score(
            html,
            "en",
            &ScoreOptions {
                footnotes: FootnoteSpeech::Inline,
                ..ScoreOptions::default()
            },
        );
        assert_eq!(
            texts(&inline),
            [
                "The tea was cold that morning.",
                "Or so she said.",
                "It stayed cold.",
                "Next paragraph."
            ]
        );
        assert_eq!(inline[1].kind, UtteranceKind::Footnote);
    }

    #[test]
    fn a_language_span_carries_its_own_language() {
        let opts = ScoreOptions::default();

        // What the book states is what is used, however short the span.
        let said = score(
            "<p>Он сказал <span lang=\"fr\">bonjour</span> и ушёл.</p>",
            "ru",
            &opts,
        );
        let french: Vec<&Utterance> = said.iter().filter(|u| u.lang == "fr").collect();
        assert_eq!(french.len(), 1);
        assert_eq!(french[0].text, "bonjour");
        assert!(said.iter().any(|u| u.lang == "ru"));

        // And where it states nothing, a passage in another alphabet is placed
        // by its own words.
        let said = score(
            "<p>Она ответила: «Je ne sais pas, mon cher ami, c'est très simple».</p>",
            "ru",
            &opts,
        );
        assert!(
            said.iter().any(|u| u.lang == "fr"),
            "no French found in {said:?}"
        );
        assert!(said.iter().any(|u| u.lang == "ru"));

        // A borrowed name is not a passage, and is left to the book's voice.
        let said = score("<p>Он купил Ford и уехал домой.</p>", "ru", &opts);
        assert!(said.iter().all(|u| u.lang == "ru"), "{said:?}");
    }

    #[test]
    fn what_is_not_prose_is_not_read() {
        let opts = ScoreOptions::default();

        let said = score(
            "<h2>Down the Rabbit-Hole</h2><p>147</p><p>Down the Rabbit-Hole</p><p>Real prose here.</p>",
            "en",
            &opts,
        );
        assert_eq!(texts(&said), ["Down the Rabbit-Hole", "Real prose here."]);

        let said = score(
            "<p>[12]</p><p>стр. 8</p><p>xii</p><p>Prose.</p>",
            "ru",
            &opts,
        );
        assert_eq!(texts(&said), ["Prose."]);

        // A chapter numbered in figures is not a folio, and neither is a
        // section numbered in roman.
        let said = score("<h2>147</h2><p>Prose.</p><h2>XIV</h2>", "en", &opts);
        assert_eq!(texts(&said), ["147", "Prose.", "XIV"]);

        // The contents, however they were set.
        let contents = "<nav><ol><li><a href=\"#c1\">One</a></li></ol></nav><p>Body.</p>";
        assert_eq!(texts(&score(contents, "en", &opts)), ["Body."]);
        let listed = "<ul><li><a href=\"#c1\">One</a></li><li><a href=\"#c2\">Two</a></li>\
             <li><a href=\"#c3\">Three</a></li></ul><p>Body.</p>";
        assert_eq!(texts(&score(listed, "en", &opts)), ["Body."]);

        // A caption is looked at, not listened to — unless it is asked for.
        let plate = "<figure><img src=\"res:a.png\"><figcaption>The White Rabbit.</figcaption></figure><p>Body.</p>";
        assert_eq!(texts(&score(plate, "en", &opts)), ["Body."]);
        let wanted = ScoreOptions {
            captions: true,
            ..ScoreOptions::default()
        };
        let said = score(plate, "en", &wanted);
        assert_eq!(said[0].kind, UtteranceKind::Caption);
        assert_eq!(said[0].text, "The White Rabbit.");
    }

    #[test]
    fn nothing_empty_is_ever_handed_to_a_voice() {
        let opts = ScoreOptions::default();
        let mut all = score(&alice_chapter(), "en", &opts);
        for html in [
            "<p>   </p><p>&nbsp;</p><p>***</p><p>— — —</p><p>…</p><p>Real.</p>",
            "<p><sup><a href=\"#n\">1</a></sup></p><p>Body.</p>",
            "<p>«»</p><p>Body.</p>",
        ] {
            all.extend(score(html, "en", &opts));
        }
        assert!(!all.is_empty());
        for utterance in &all {
            assert!(!utterance.text.trim().is_empty(), "{utterance:?}");
            assert!(
                utterance.text.chars().any(char::is_alphanumeric),
                "{utterance:?}"
            );
            assert!(!utterance.lang.is_empty(), "{utterance:?}");
            assert!(!utterance.text.contains("  "), "{utterance:?}");
        }
    }

    #[test]
    fn emphasis_is_carried_over() {
        let said = score(
            "<p><em>Everything</em> was wrong.</p><p><em>All of it was wrong.</em></p>",
            "en",
            &ScoreOptions::default(),
        );
        assert!(!said[0].emphasis, "{:?}", said[0]);
        assert!(said[1].emphasis, "{:?}", said[1]);
    }

    #[test]
    fn a_roman_numeral_is_read_as_a_number() {
        assert_eq!(roman_value("XIV"), Some(14));
        assert_eq!(roman_value("MCMLXXXIV"), Some(1984));
        assert_eq!(roman_value("IIII"), None);
        assert_eq!(roman_value("Alice"), None);
        assert_eq!(roman_value(""), None);

        let said = score(
            "<h2>CHAPTER I. Down the Rabbit-Hole</h2>",
            "en",
            &ScoreOptions::default(),
        );
        assert_eq!(said[0].text, "Chapter 1. Down the Rabbit-Hole");

        // A lone "I" is a pronoun everywhere else, and stays one.
        let said = score(
            "<p>I said it. I meant it.</p>",
            "en",
            &ScoreOptions::default(),
        );
        assert_eq!(texts(&said), ["I said it.", "I meant it."]);
    }

    #[test]
    fn a_long_sentence_is_cut_where_it_can_be_breathed() {
        let clause = "the road went on and on past the hedges and the ditches, ";
        let html = format!("<p>{}</p>", clause.repeat(12));
        let said = score(&html, "en", &ScoreOptions::default());
        assert!(said.len() > 1);
        for utterance in &said {
            assert!(
                utterance.end - utterance.start <= LONGEST + 8,
                "{utterance:?}"
            );
        }
    }

    #[test]
    fn malformed_markup_does_not_panic() {
        for input in [
            "<p",
            "<",
            "<<<",
            "<p>unclosed",
            "</p>",
            "<a href=\"unterminated>text",
            "<!-- unterminated",
            "<p>&",
            "&#;&#x;&nosuch;",
            "<img src=",
            "\u{1F600}<p>a</p>",
            "<sup><sup><sup>1",
            "<blockquote><p>a</blockquote></p>",
            "<p lang=\"\">x</p>",
            "<p lang=\"РУ_ru\">Он ушёл.</p>",
        ] {
            for footnotes in [
                FootnoteSpeech::Skip,
                FootnoteSpeech::After,
                FootnoteSpeech::Inline,
            ] {
                let opts = ScoreOptions {
                    footnotes,
                    ..ScoreOptions::default()
                };
                let said = score(input, "", &opts);
                for utterance in said {
                    assert!(!utterance.text.trim().is_empty(), "{input:?}");
                }
            }
        }
        assert_eq!(tidy_tag("РУ_ru"), "ру-RU");
        assert_eq!(tidy_tag("fr_FR"), "fr-FR");
        assert_eq!(tidy_tag("zh_hant_tw"), "zh-Hant-TW");
    }
}
