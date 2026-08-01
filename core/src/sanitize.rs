//! HTML cleaning.
//!
//! Chapter HTML is injected into the reading page, so this is a security
//! boundary as much as a typographic one. It is also where the design system is
//! enforced: books arrive full of publisher CSS — coloured headings, multi-
//! column layouts, decorative rules — and all of it must go. The page is set by
//! Rubric, not by the publisher.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use ammonia::{Builder, UrlRelative};

/// Clean a chapter fragment.
///
/// Removes: `<script>`, `<style>`, `<link>`, `<meta>`, `<iframe>`, `<object>`,
/// every `on*` handler, every `style` attribute, every `class` that is not a
/// link target, and all `src`/`href` schemes except `res:`, `#fragment` and
/// `mailto:`.
///
/// Keeps: paragraphs, headings, emphasis, blockquotes, lists, tables, `<img>`,
/// `<sup>`/`<sub>`, `<hr>` and anchors — the structural vocabulary a book
/// actually uses.
///
/// Link targets in a book are `id` attributes, so `id` survives and `class`
/// never does: there is no class a chapter could carry that Rubric would honour.
pub fn clean_fragment(html: &str) -> String {
    cleaner().clean(html).to_string()
}

fn cleaner() -> &'static Builder<'static> {
    static CLEANER: OnceLock<Builder<'static>> = OnceLock::new();
    CLEANER.get_or_init(|| {
        let mut builder = Builder::empty();
        builder
            .tags(HashSet::from(ALLOWED_TAGS))
            .clean_content_tags(HashSet::from(DROPPED_WITH_CONTENT))
            .generic_attributes(HashSet::from(["id", "lang", "xml:lang", "dir"]))
            .generic_attribute_prefixes(HashSet::new())
            .tag_attributes(tag_attributes())
            .url_schemes(HashSet::from(["res", "mailto"]))
            .url_relative(UrlRelative::Custom(Box::new(fragment_only)))
            .allowed_classes(HashMap::new())
            .link_rel(None)
            .strip_comments(true);
        builder
    })
}

/// The only relative reference a chapter may keep is one into itself.
fn fragment_only(url: &str) -> Option<Cow<'_, str>> {
    if url.starts_with('#') && url.len() > 1 {
        Some(Cow::Borrowed(url))
    } else {
        None
    }
}

#[rustfmt::skip]
const ALLOWED_TAGS: [&str; 63] = [
    "a", "abbr", "article", "aside", "b", "bdi", "bdo", "big", "blockquote", "br", "caption",
    "cite", "code", "col", "colgroup", "dd", "del", "dfn", "div", "dl", "dt", "em", "figcaption",
    "figure", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "ins", "kbd", "li", "mark",
    "ol", "p", "pre", "q", "rp", "rt", "ruby", "s", "samp", "section", "small", "span", "strong",
    "sub", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "u", "ul", "var", "wbr",
];

/// Tags whose contents are discarded along with the tag. `<link>`, `<meta>`,
/// `<iframe>` and friends are simply absent from [`ALLOWED_TAGS`], which drops
/// the element but keeps any fallback prose inside it; these carry no prose at
/// all, so their text would be leaked markup if we kept it.
const DROPPED_WITH_CONTENT: [&str; 12] = [
    "script", "style", "head", "title", "template", "noscript", "svg", "math", "canvas", "select",
    "textarea", "button",
];

fn tag_attributes() -> HashMap<&'static str, HashSet<&'static str>> {
    HashMap::from([
        ("a", HashSet::from(["href", "name", "title"])),
        ("abbr", HashSet::from(["title"])),
        ("blockquote", HashSet::from(["cite"])),
        ("col", HashSet::from(["span"])),
        ("colgroup", HashSet::from(["span"])),
        ("del", HashSet::from(["cite", "datetime"])),
        ("dfn", HashSet::from(["title"])),
        (
            "img",
            HashSet::from(["alt", "height", "src", "title", "width"]),
        ),
        ("ins", HashSet::from(["cite", "datetime"])),
        ("li", HashSet::from(["value"])),
        ("ol", HashSet::from(["reversed", "start", "type"])),
        ("q", HashSet::from(["cite"])),
        ("td", HashSet::from(["colspan", "headers", "rowspan"])),
        (
            "th",
            HashSet::from(["abbr", "colspan", "headers", "rowspan", "scope"]),
        ),
    ])
}

/// Visible text of an HTML fragment, with whitespace collapsed. Used for search
/// indexing, highlight offsets and excerpts. Offsets produced here must agree
/// with what the reading view sees, so this is the single definition of
/// "character position within a chapter" in the product.
///
/// The rules, stated once so the interface can match them: character references
/// are resolved; runs of ASCII whitespace collapse to one space; a block-level
/// boundary counts as whitespace, an inline one does not, so `<p>a</p><p>b</p>`
/// is `a b` and `<b>a</b><i>b</i>` is `ab`; leading and trailing space is gone.
/// `&nbsp;` is a character, not whitespace, and survives as U+00A0.
///
/// The input is expected to have been through [`clean_fragment`], which is true
/// of every [`crate::Chapter`]. Malformed markup that a real parser would
/// repair — a reference missing its semicolon, say — is repaired there.
pub fn text_of(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut pending = false;
    let mut skipping: Option<(&str, usize)> = None;

    for token in Scanner::new(html) {
        match token {
            Token::Open {
                name, self_closing, ..
            } => {
                if let Some((tag, depth)) = &mut skipping {
                    if !self_closing && name.eq_ignore_ascii_case(tag) {
                        *depth += 1;
                    }
                    continue;
                }
                if DROPPED_WITH_CONTENT
                    .iter()
                    .any(|t| name.eq_ignore_ascii_case(t))
                {
                    pending = true;
                    if !self_closing {
                        skipping = Some((name, 1));
                    }
                    continue;
                }
                if breaks_text(name) {
                    pending = true;
                }
            }
            Token::Close { name, .. } => {
                if let Some((tag, depth)) = &mut skipping {
                    if name.eq_ignore_ascii_case(tag) {
                        *depth -= 1;
                        if *depth == 0 {
                            skipping = None;
                        }
                    }
                    continue;
                }
                if breaks_text(name) {
                    pending = true;
                }
            }
            Token::Text(raw) => {
                if skipping.is_none() {
                    push_text(&mut out, &decode_entities(raw), &mut pending);
                }
            }
            Token::Other(_) => {}
        }
    }
    out
}

fn push_text(out: &mut String, text: &str, pending: &mut bool) {
    for ch in text.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{0C}') {
            if !out.is_empty() {
                *pending = true;
            }
        } else {
            if *pending && !out.is_empty() {
                out.push(' ');
            }
            *pending = false;
            out.push(ch);
        }
    }
}

/// Whether an element boundary reads as whitespace. Everything not listed here
/// is inline, including tags we have never heard of — a made-up element inside
/// a word must not split the word.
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

/// Rewrite `src` and `href` attributes through `resolve`, which maps an
/// original reference to a `res:<name>` form. Returning `None` drops the
/// element for images and unwraps it for anchors.
///
/// References that are already a bare `#fragment` point inside the chapter and
/// are left alone; `resolve` is never asked about them.
pub fn rewrite_refs(html: &str, resolve: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(html.len());
    let mut anchors: Vec<bool> = Vec::new();

    for token in Scanner::new(html) {
        match token {
            Token::Open {
                raw,
                name,
                attrs,
                self_closing,
            } => {
                let is_img = name.eq_ignore_ascii_case("img");
                let is_anchor = name.eq_ignore_ascii_case("a");
                let mut parsed = parse_attrs(attrs);
                let mut changed = false;
                let mut discard = false;

                for attr in &mut parsed {
                    if !attr.name.eq_ignore_ascii_case("src")
                        && !attr.name.eq_ignore_ascii_case("href")
                    {
                        continue;
                    }
                    let Some(value) = attr.value.as_deref() else {
                        continue;
                    };
                    if value.is_empty() || value.starts_with('#') {
                        continue;
                    }
                    match resolve(value) {
                        Some(resolved) => {
                            if resolved != value {
                                attr.value = Some(resolved);
                                changed = true;
                            }
                        }
                        None if is_img || is_anchor => discard = true,
                        None => {
                            attr.value = None;
                            attr.name = String::new();
                            changed = true;
                        }
                    }
                }

                if is_anchor && !self_closing {
                    anchors.push(discard);
                }
                if discard {
                    continue;
                }
                if changed {
                    parsed.retain(|a| !a.name.is_empty());
                    out.push_str(&render_tag(name, &parsed, self_closing));
                } else {
                    out.push_str(raw);
                }
            }
            Token::Close { raw, name } => {
                if name.eq_ignore_ascii_case("a") {
                    if let Some(unwrapped) = anchors.pop() {
                        if unwrapped {
                            continue;
                        }
                    }
                }
                out.push_str(raw);
            }
            Token::Text(raw) | Token::Other(raw) => out.push_str(raw),
        }
    }
    out
}

struct Attr {
    name: String,
    value: Option<String>,
}

fn parse_attrs(attrs: &str) -> Vec<Attr> {
    let bytes = attrs.as_bytes();
    let mut out = Vec::new();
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
        let name = attrs[start..i].to_string();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = None;
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = Some(decode_entities(&attrs[start..i]).into_owned());
                i += 1;
            } else {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = Some(decode_entities(&attrs[start..i]).into_owned());
            }
        }
        out.push(Attr { name, value });
    }
    out
}

fn render_tag(name: &str, attrs: &[Attr], self_closing: bool) -> String {
    let mut out = String::with_capacity(name.len() + 16);
    out.push('<');
    out.push_str(name);
    for attr in attrs {
        out.push(' ');
        out.push_str(&attr.name);
        if let Some(value) = &attr.value {
            out.push_str("=\"");
            for ch in value.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '"' => out.push_str("&quot;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    _ => out.push(ch),
                }
            }
            out.push('"');
        }
    }
    if self_closing {
        out.push_str(" /");
    }
    out.push('>');
    out
}

enum Token<'a> {
    Text(&'a str),
    Open {
        raw: &'a str,
        name: &'a str,
        attrs: &'a str,
        self_closing: bool,
    },
    Close {
        raw: &'a str,
        name: &'a str,
    },
    /// Comment, doctype or processing instruction, kept verbatim.
    Other(&'a str),
}

/// A tag scanner, not a parser: it never builds a tree and never corrects
/// nesting. Both consumers here work token by token, and the input is often
/// malformed enough that a real parse would disagree with the reading view
/// anyway.
struct Scanner<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str) -> Self {
        Scanner { src, pos: 0 }
    }
}

impl<'a> Iterator for Scanner<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let rest = self.src.get(self.pos..)?;
        if rest.is_empty() {
            return None;
        }
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            self.pos += end;
            return Some(Token::Text(&rest[..end]));
        }
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").map_or(rest.len(), |i| i + 7);
            self.pos += end;
            return Some(Token::Other(&rest[..end]));
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest.find('>').map_or(rest.len(), |i| i + 1);
            self.pos += end;
            return Some(Token::Other(&rest[..end]));
        }

        let closing = rest.starts_with("</");
        let name_at = if closing { 2 } else { 1 };
        let starts_name = rest
            .as_bytes()
            .get(name_at)
            .is_some_and(u8::is_ascii_alphabetic);
        if !starts_name {
            self.pos += 1;
            return Some(Token::Text(&rest[..1]));
        }

        let gt = tag_end(rest);
        let end = (gt + 1).min(rest.len());
        let body = &rest[name_at..gt];
        let name_len = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let name = &body[..name_len];
        let attrs = &body[name_len..];
        self.pos += end;

        if closing {
            Some(Token::Close {
                raw: &rest[..end],
                name,
            })
        } else {
            Some(Token::Open {
                raw: &rest[..end],
                name,
                attrs,
                self_closing: attrs.trim_end().ends_with('/'),
            })
        }
    }
}

/// Index of the `>` that closes a tag, or the length of the input if there is
/// none. Quoted attribute values may contain `>`.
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

fn decode_entities(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        // A reference longer than this is not one; `&` is a common bare
        // character in badly escaped books. The cap counts bytes, so walk it
        // back off any character it lands inside.
        let mut limit = after.len().min(32);
        while !after.is_char_boundary(limit) {
            limit -= 1;
        }
        match after[..limit].find(';').and_then(|end| {
            entity_value(&after[..end]).map(|ch| {
                out.push(ch);
                end + 1
            })
        }) {
            Some(consumed) => rest = &after[consumed..],
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn entity_value(body: &str) -> Option<char> {
    if let Some(digits) = body.strip_prefix('#') {
        let code = match digits.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => digits.parse::<u32>().ok()?,
        };
        // Browsers remap numeric references in the C1 range to Windows-1252,
        // and chapter offsets have to agree with the browser.
        if (0x80..=0x9F).contains(&code) {
            return Some(CP1252_C1[(code - 0x80) as usize]);
        }
        if code == 0 || (0xD800..=0xDFFF).contains(&code) {
            return Some('\u{FFFD}');
        }
        return Some(char::from_u32(code).unwrap_or('\u{FFFD}'));
    }
    if let Some(index) = LATIN1_ENTITIES.iter().position(|name| *name == body) {
        return char::from_u32(0xA0 + index as u32);
    }
    NAMED_ENTITIES
        .iter()
        .find(|(name, _)| *name == body)
        .map(|(_, ch)| *ch)
}

const CP1252_C1: [char; 32] = [
    '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{FFFD}', '\u{17D}', '\u{FFFD}',
    '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{FFFD}', '\u{17E}', '\u{178}',
];

/// Names for U+00A0 through U+00FF, in order.
const LATIN1_ENTITIES: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

/// The rest of HTML 4's named references. HTML 5 defines some two thousand
/// more; books use these. An unrecognised name is left as literal text, which
/// is what a browser shows too.
const NAMED_ENTITIES: &[(&str, char)] = &[
    ("Alpha", '\u{391}'),
    ("Beta", '\u{392}'),
    ("Chi", '\u{3A7}'),
    ("Dagger", '\u{2021}'),
    ("Delta", '\u{394}'),
    ("Epsilon", '\u{395}'),
    ("Eta", '\u{397}'),
    ("Gamma", '\u{393}'),
    ("Iota", '\u{399}'),
    ("Kappa", '\u{39A}'),
    ("Lambda", '\u{39B}'),
    ("Mu", '\u{39C}'),
    ("Nu", '\u{39D}'),
    ("OElig", '\u{152}'),
    ("Omega", '\u{3A9}'),
    ("Omicron", '\u{39F}'),
    ("Phi", '\u{3A6}'),
    ("Pi", '\u{3A0}'),
    ("Prime", '\u{2033}'),
    ("Psi", '\u{3A8}'),
    ("Rho", '\u{3A1}'),
    ("Scaron", '\u{160}'),
    ("Sigma", '\u{3A3}'),
    ("Tau", '\u{3A4}'),
    ("Theta", '\u{398}'),
    ("Upsilon", '\u{3A5}'),
    ("Xi", '\u{39E}'),
    ("Yuml", '\u{178}'),
    ("Zeta", '\u{396}'),
    ("alpha", '\u{3B1}'),
    ("amp", '&'),
    ("apos", '\''),
    ("asymp", '\u{2248}'),
    ("bdquo", '\u{201E}'),
    ("beta", '\u{3B2}'),
    ("bull", '\u{2022}'),
    ("cap", '\u{2229}'),
    ("chi", '\u{3C7}'),
    ("circ", '\u{2C6}'),
    ("clubs", '\u{2663}'),
    ("cup", '\u{222A}'),
    ("dagger", '\u{2020}'),
    ("darr", '\u{2193}'),
    ("delta", '\u{3B4}'),
    ("diams", '\u{2666}'),
    ("emsp", '\u{2003}'),
    ("ensp", '\u{2002}'),
    ("epsilon", '\u{3B5}'),
    ("equiv", '\u{2261}'),
    ("eta", '\u{3B7}'),
    ("euro", '\u{20AC}'),
    ("fnof", '\u{192}'),
    ("frasl", '\u{2044}'),
    ("gamma", '\u{3B3}'),
    ("ge", '\u{2265}'),
    ("gt", '>'),
    ("harr", '\u{2194}'),
    ("hearts", '\u{2665}'),
    ("hellip", '\u{2026}'),
    ("horbar", '\u{2015}'),
    ("infin", '\u{221E}'),
    ("int", '\u{222B}'),
    ("iota", '\u{3B9}'),
    ("kappa", '\u{3BA}'),
    ("lambda", '\u{3BB}'),
    ("laquo", '\u{AB}'),
    ("larr", '\u{2190}'),
    ("ldquo", '\u{201C}'),
    ("le", '\u{2264}'),
    ("loz", '\u{25CA}'),
    ("lowast", '\u{2217}'),
    ("lrm", '\u{200E}'),
    ("lsaquo", '\u{2039}'),
    ("lsquo", '\u{2018}'),
    ("lt", '<'),
    ("mdash", '\u{2014}'),
    ("minus", '\u{2212}'),
    ("mu", '\u{3BC}'),
    ("ndash", '\u{2013}'),
    ("ne", '\u{2260}'),
    ("nu", '\u{3BD}'),
    ("oelig", '\u{153}'),
    ("oline", '\u{203E}'),
    ("omega", '\u{3C9}'),
    ("omicron", '\u{3BF}'),
    ("permil", '\u{2030}'),
    ("phi", '\u{3C6}'),
    ("pi", '\u{3C0}'),
    ("prime", '\u{2032}'),
    ("psi", '\u{3C8}'),
    ("quot", '"'),
    ("radic", '\u{221A}'),
    ("rarr", '\u{2192}'),
    ("rdquo", '\u{201D}'),
    ("rho", '\u{3C1}'),
    ("rlm", '\u{200F}'),
    ("rsaquo", '\u{203A}'),
    ("rsquo", '\u{2019}'),
    ("sbquo", '\u{201A}'),
    ("scaron", '\u{161}'),
    ("sigma", '\u{3C3}'),
    ("sigmaf", '\u{3C2}'),
    ("spades", '\u{2660}'),
    ("tau", '\u{3C4}'),
    ("theta", '\u{3B8}'),
    ("thinsp", '\u{2009}'),
    ("tilde", '\u{2DC}'),
    ("trade", '\u{2122}'),
    ("uarr", '\u{2191}'),
    ("upsilon", '\u{3C5}'),
    ("xi", '\u{3BE}'),
    ("zeta", '\u{3B6}'),
    ("zwj", '\u{200D}'),
    ("zwnj", '\u{200C}'),
];

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: &[u8] = include_bytes!("../tests/fixtures/alice.epub");

    fn alice_chapter() -> String {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(ALICE)).expect("fixture is a zip");
        let mut file = zip
            .by_name("OEBPS/6260297267691793459_11-h-1.htm.html")
            .expect("fixture has chapter 1");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).expect("chapter reads");
        String::from_utf8(bytes).expect("chapter is utf-8")
    }

    #[test]
    fn scripts_and_their_contents_are_gone() {
        let out = clean_fragment("<p>a</p><script>alert('x')</script><p>b</p>");
        assert_eq!(out, "<p>a</p><p>b</p>");
        assert!(!clean_fragment("<style>p{color:red}</style><p>a</p>").contains("color"));
    }

    #[test]
    fn event_handlers_and_presentation_are_stripped() {
        let out = clean_fragment(
            r#"<p onclick="steal()" style="color:red" class="chapter-red" id="p1">a</p>"#,
        );
        assert_eq!(out, r#"<p id="p1">a</p>"#);
    }

    #[test]
    fn only_three_reference_forms_survive() {
        let kept = clean_fragment(
            r##"<img src="res:cover.jpg"><a href="#note1">n</a><a href="mailto:a@b.c">m</a>"##,
        );
        assert!(kept.contains(r#"src="res:cover.jpg""#));
        assert!(kept.contains(r##"href="#note1""##));
        assert!(kept.contains(r#"href="mailto:a@b.c""#));

        for bad in [
            "http://tracker.example/pixel.gif",
            "https://tracker.example/pixel.gif",
            "file:///etc/passwd",
            "data:text/html;base64,PHNjcmlwdD4=",
            "javascript:alert(1)",
            "//tracker.example/pixel.gif",
            "../images/plate.png",
            "/absolute/plate.png",
        ] {
            let out = clean_fragment(&format!(r#"<img src="{bad}">"#));
            assert!(!out.contains(bad), "{bad} survived as {out}");
        }
    }

    #[test]
    fn an_empty_fragment_href_is_not_a_link_target() {
        assert_eq!(clean_fragment(r##"<a href="#">x</a>"##), "<a>x</a>");
    }

    #[test]
    fn structure_a_book_uses_is_kept() {
        let input = "<h2>Title</h2><blockquote><p>q</p></blockquote><ul><li>a</li></ul>\
             <table><tbody><tr><td>c</td></tr></tbody></table><hr><p>x<sup>1</sup><sub>2</sub></p>";
        let out = clean_fragment(input);
        for tag in [
            "<h2>",
            "<blockquote>",
            "<ul>",
            "<li>",
            "<td>",
            "<hr>",
            "<sup>",
            "<sub>",
        ] {
            assert!(out.contains(tag), "{tag} was dropped: {out}");
        }
    }

    #[test]
    fn cleaning_alice_leaves_prose_and_no_stylesheet() {
        let cleaned = clean_fragment(&alice_chapter());
        assert!(cleaned.contains("Down the Rabbit-Hole"));
        assert!(!cleaned.contains("stylesheet"));
        assert!(!cleaned.contains("pgepub.css"));
        assert!(!cleaned.contains("Project Gutenberg</title>"));
        assert!(!cleaned.contains("class="));
        assert!(!cleaned.contains("<link"));
        assert!(!cleaned.contains("<meta"));
        assert!(cleaned.contains(r#"id="pgepubid00003""#));
    }

    #[test]
    fn cleaning_is_idempotent() {
        let once = clean_fragment(&alice_chapter());
        assert_eq!(clean_fragment(&once), once);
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
        ] {
            let _ = clean_fragment(input);
            let _ = text_of(input);
            let _ = rewrite_refs(input, &|_| None);
        }
    }

    #[test]
    fn a_bare_ampersand_before_multibyte_text_is_not_a_reference() {
        // The scan for a reference's `;` is capped in bytes; a curly quote
        // straddling that cap must not be split. Real books do this constantly.
        for filler in ["\u{201c}", "\u{a0}", "\u{4e00}", "\u{1F600}"] {
            let text = format!("<p>Tom & Jerry {}</p>", filler.repeat(40));
            assert!(text_of(&text).contains('&'), "{text}");
        }
        assert_eq!(text_of("<p>a &amp; b</p>"), "a & b");
    }

    #[test]
    fn text_ignores_markup_and_collapses_space() {
        assert_eq!(text_of("<p>  hello   world  </p>"), "hello world");
        assert_eq!(text_of("<p>a\n\tb</p>"), "a b");
        assert_eq!(text_of("   "), "");
        assert_eq!(text_of(""), "");
    }

    #[test]
    fn inline_tags_do_not_split_words() {
        assert_eq!(text_of("<p>un<i>der</i>stand</p>"), "understand");
        assert_eq!(text_of("<b>a</b><i>b</i><span>c</span>"), "abc");
        assert_eq!(text_of("<p>word<sup>1</sup> next</p>"), "word1 next");
    }

    #[test]
    fn block_tags_are_a_word_boundary() {
        assert_eq!(text_of("<p>a</p><p>b</p>"), "a b");
        assert_eq!(text_of("<li>a</li><li>b</li>"), "a b");
        assert_eq!(text_of("a<br>b"), "a b");
        assert_eq!(text_of("<td>a</td><td>b</td>"), "a b");
        assert_eq!(text_of("<h1>T</h1><p>body</p>"), "T body");
    }

    #[test]
    fn nesting_is_followed_to_the_bottom() {
        let deep =
            "<div><blockquote><p>one <em>two <strong>three</strong></em></p></blockquote></div>";
        assert_eq!(text_of(deep), "one two three");
    }

    #[test]
    fn entities_become_characters() {
        assert_eq!(text_of("<p>a&amp;b</p>"), "a&b");
        assert_eq!(text_of("<p>&lt;p&gt;</p>"), "<p>");
        assert_eq!(
            text_of("<p>&ldquo;quoted&rdquo;</p>"),
            "\u{201C}quoted\u{201D}"
        );
        assert_eq!(text_of("<p>caf&eacute;</p>"), "café");
        assert_eq!(text_of("<p>&#65;&#x42;&#x43;</p>"), "ABC");
        assert_eq!(text_of("<p>&#8212;</p>"), "\u{2014}");
        assert_eq!(text_of("<p>&#147;curly&#148;</p>"), "\u{201C}curly\u{201D}");
    }

    #[test]
    fn a_broken_reference_stays_literal() {
        assert_eq!(text_of("<p>&nosuchname;</p>"), "&nosuchname;");
        assert_eq!(text_of("<p>AT&T</p>"), "AT&T");
    }

    /// A reference missing its semicolon is a legacy reference, and a browser
    /// resolves the longest name it can find inside it. Cleaning settles that
    /// question — it runs a real HTML parser — and text_of reads its output, so
    /// the two agree on the visible text without text_of knowing the rule.
    #[test]
    fn legacy_references_are_settled_by_cleaning() {
        for input in [
            "<p>Tom &amp Jerry</p>",
            "<p>&notanentity;</p>",
            "<p>50&deg</p>",
        ] {
            let cleaned = clean_fragment(input);
            assert_eq!(text_of(&cleaned), text_of(&clean_fragment(&cleaned)));
        }
        assert_eq!(
            text_of(&clean_fragment("<p>Tom &amp Jerry</p>")),
            "Tom & Jerry"
        );
        assert_eq!(text_of(&clean_fragment("<p>50&deg</p>")), "50°");
    }

    #[test]
    fn nbsp_is_a_character_not_whitespace() {
        assert_eq!(text_of("<p>M.&nbsp;Dupont</p>"), "M.\u{A0}Dupont");
        assert_eq!(text_of("<p>a&nbsp;&nbsp;b</p>"), "a\u{A0}\u{A0}b");
    }

    #[test]
    fn cyrillic_and_cjk_survive_intact() {
        let ru = "<p>Он <em>сказал</em>: «да».</p>";
        assert_eq!(text_of(ru), "Он сказал: «да».");
        assert_eq!(text_of(ru).chars().count(), 16);

        let zh = "<p>他<em>说</em>：好。</p>";
        assert_eq!(text_of(zh), "他说：好。");
        assert_eq!(text_of(zh).chars().count(), 5);

        let ja = "<ruby>漢<rt>かん</rt></ruby>字";
        assert_eq!(text_of(ja), "漢かん字");
    }

    #[test]
    fn hidden_elements_contribute_no_text() {
        assert_eq!(
            text_of("<p>a</p><script>var x = 1;</script><p>b</p>"),
            "a b"
        );
        assert_eq!(text_of("<head><title>T</title></head><p>b</p>"), "b");
        assert_eq!(text_of("<style>p{content:'x'}</style>a"), "a");
    }

    #[test]
    fn comments_are_not_text() {
        assert_eq!(text_of("<p>a<!-- hidden -->b</p>"), "ab");
        assert_eq!(text_of("<!DOCTYPE html><p>a</p>"), "a");
    }

    #[test]
    fn offsets_index_the_visible_text() {
        let html = "<p>The <em>White</em> Rabbit</p>";
        let text = text_of(html);
        assert_eq!(text, "The White Rabbit");
        let start = text.find("White").unwrap_or_default();
        assert_eq!(&text[start..start + 5], "White");
    }

    #[test]
    fn alice_text_reads_as_prose() {
        let text = text_of(&clean_fragment(&alice_chapter()));
        assert!(text.starts_with("CHAPTER I. Down the Rabbit-Hole"));
        assert!(text.contains("Alice was beginning to get very tired"));
        assert!(!text.contains("  "));
        assert!(!text.contains('<'));
        assert!(!text.contains("Ebookmaker"));
        assert_eq!(text.trim(), text);
    }

    #[test]
    fn text_of_sanitised_alice_matches_text_of_raw_body() {
        let chapter = alice_chapter();
        let body = chapter
            .split_once("<body")
            .and_then(|(_, r)| r.split_once('>'));
        let body = body.map(|(_, r)| r).unwrap_or_default();
        assert_eq!(text_of(&clean_fragment(&chapter)), text_of(body));
    }

    #[test]
    fn references_are_rewritten_through_the_resolver() {
        let out = rewrite_refs(r#"<img src="images/plate.png" alt="a">"#, &|r| {
            Some(format!("res:{}", r.replace('/', "-")))
        });
        assert_eq!(out, r#"<img src="res:images-plate.png" alt="a">"#);
    }

    #[test]
    fn an_unresolvable_image_is_dropped_and_an_anchor_unwrapped() {
        assert_eq!(
            rewrite_refs(r#"<p>a<img src="gone.png">b</p>"#, &|_| None),
            "<p>ab</p>"
        );
        assert_eq!(
            rewrite_refs(r#"<p><a href="missing.xhtml">see this</a></p>"#, &|_| None),
            "<p>see this</p>"
        );
    }

    #[test]
    fn a_fragment_reference_is_never_resolved() {
        let out = rewrite_refs(r##"<a href="#note1">1</a>"##, &|_| {
            panic!("the resolver was asked about a fragment")
        });
        assert_eq!(out, r##"<a href="#note1">1</a>"##);
    }

    #[test]
    fn unwrapping_keeps_other_anchors_paired() {
        let input = r#"<a href="a.xhtml">one</a><a href="b.xhtml">two</a>"#;
        let out = rewrite_refs(input, &|r| (r == "b.xhtml").then(|| "res:b".to_string()));
        assert_eq!(out, r#"one<a href="res:b">two</a>"#);
    }

    #[test]
    fn rewriting_preserves_entities_in_values() {
        let out = rewrite_refs(r#"<img src="a&amp;b.png" alt="x &amp; y">"#, &|r| {
            assert_eq!(r, "a&b.png");
            Some("res:a&b.png".to_string())
        });
        assert_eq!(out, r#"<img src="res:a&amp;b.png" alt="x &amp; y">"#);
        assert_eq!(text_of(&format!("<p>{}</p>", out)), "");
    }

    #[test]
    fn untouched_markup_is_returned_byte_for_byte() {
        let input = "<p class='x'>text <b>bold</b></p>";
        assert_eq!(rewrite_refs(input, &|r| Some(r.to_string())), input);
    }

    #[test]
    fn rewriting_alice_then_cleaning_leaves_no_stray_references() {
        let out = rewrite_refs(&alice_chapter(), &|_| None);
        let cleaned = clean_fragment(&out);
        assert!(!cleaned.contains("href=\"http"));
        assert!(!cleaned.contains(".css"));
        assert!(cleaned.contains("Down the Rabbit-Hole"));
    }
}
