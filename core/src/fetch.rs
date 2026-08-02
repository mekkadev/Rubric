//! Getting books off the internet.
//!
//! The interface accepts one thing: an address. Whatever a reader pastes should
//! end up as a book if a book is reachable from it — a direct file link, a
//! Project Gutenberg or Standard Ebooks landing page, a redirect chain, a
//! `Content-Disposition` attachment with no extension in the URL.

use std::sync::OnceLock;
use std::time::Duration;

use ureq::ResponseExt;

use crate::model::Format;
use crate::{Error, Result};

/// A downloaded file, before detection.
#[derive(Debug, Clone)]
pub struct Download {
    pub bytes: Vec<u8>,
    /// Best available filename: `Content-Disposition`, else the last URL
    /// segment, else `download`.
    pub filename: String,
    pub content_type: Option<String>,
    /// The address actually fetched, after redirects and page resolution. This
    /// is what the library records as the book's source.
    pub final_url: String,
}

const MAX_REDIRECTS: u32 = 8;

/// How many times we will follow a page to another page. One hop covers a
/// catalogue entry linking its download; two covers a catalogue that puts the
/// downloads on a separate page. Past that we are browsing, not fetching.
const MAX_PAGE_HOPS: usize = 2;

const USER_AGENT: &str = concat!("Rubric/", env!("CARGO_PKG_VERSION"));

/// Visible characters below which an HTML response cannot be a book. Landing
/// pages are mostly navigation; a chapter is mostly text.
const PROSE_CHARS: usize = 4096;

/// Prose per link a page must carry to read as a book rather than an index.
const CHARS_PER_LINK: usize = 500;

/// Fetch an address and return the bytes of a book.
///
/// Requirements:
///
/// * Follow up to 8 redirects; refuse to leave `http`/`https`.
/// * Refuse anything over [`crate::MAX_BOOK_BYTES`], checking
///   `Content-Length` first and enforcing the cap during streaming too, since
///   the header lies.
/// * Send a real `User-Agent`; some catalogues refuse empty ones.
/// * If the response is an HTML page rather than a book, hand it to
///   [`resolve_book_link`] and fetch what that finds. If it finds nothing,
///   fail with [`crate::Error::NotABook`] — not with a book made of the web
///   page.
pub fn download(url: &str) -> Result<Download> {
    let mut target = match address(url) {
        Some(_) => url.trim().to_string(),
        None => {
            return Err(Error::Unreachable {
                url: url.to_string(),
            })
        }
    };
    let mut seen = vec![target.clone()];

    for _ in 0..=MAX_PAGE_HOPS {
        let fetched = get(&target)?;
        if crate::detect::detect(&fetched.bytes, &fetched.filename) != Format::Html {
            return Ok(fetched);
        }

        let page = String::from_utf8_lossy(&fetched.bytes);
        match resolve_book_link(&page, &fetched.final_url) {
            Some(next) if !seen.contains(&next) => {
                seen.push(next.clone());
                target = next;
            }
            // Nothing linked. A single-file HTML book is still a book, but a
            // catalogue entry is not, and the difference is how much of the
            // page is prose.
            _ => {
                return if reads_as_prose(&page) {
                    Ok(fetched)
                } else {
                    Err(Error::NotABook)
                }
            }
        }
    }
    Err(Error::NotABook)
}

/// Find the best book file linked from an HTML page.
///
/// Prefer, in order: EPUB, FB2, AZW3, MOBI, PDF, plain text. Ignore links
/// marked as samples, excerpts or "with images" duplicates when a plain
/// alternative exists. Resolve relative links against `base_url`.
pub fn resolve_book_link(html: &str, base_url: &str) -> Option<String> {
    let mut best: Option<(u8, u32, usize, String)> = None;

    for (order, link) in links(html).into_iter().enumerate() {
        let Some(resolved) = join(base_url, &link.href) else {
            continue;
        };
        let path = address(&resolved).map(|a| a.path).unwrap_or_default();
        let path_tokens = tokens(&path);
        let text = link.text.to_lowercase();
        if is_partial(&path_tokens, &text) {
            continue;
        }

        let Some(rank) = rank_of_tokens(&path_tokens)
            .or_else(|| link.mime.as_deref().and_then(rank_of_mime))
            .or_else(|| rank_of_tokens(&tokens(&text)))
        else {
            continue;
        };

        let score = (rank, penalty(&path_tokens, &text), order, resolved);
        if best.as_ref().is_none_or(|current| score < *current) {
            best = Some(score);
        }
    }

    best.map(|(_, _, _, url)| url)
}

/// Derive a filename from a URL and an optional `Content-Disposition` header.
/// Percent-decodes, strips query strings, and rejects path separators.
pub fn filename_for(url: &str, content_disposition: Option<&str>) -> String {
    content_disposition
        .and_then(disposition_filename)
        .as_deref()
        .and_then(usable_name)
        .or_else(|| url_filename(url))
        .unwrap_or_else(|| "download".to_string())
}

fn get(url: &str) -> Result<Download> {
    let mut response = agent()
        .get(url)
        .call()
        .map_err(|error| unreachable(url, error))?;

    let final_url = response.get_uri().to_string();
    if address(&final_url).is_none() {
        return Err(Error::Unreachable { url: final_url });
    }

    let content_type = header(&response, "content-type");
    let disposition = header(&response, "content-disposition");
    if let Some(length) =
        header(&response, "content-length").and_then(|value| value.trim().parse::<u64>().ok())
    {
        if length > crate::MAX_BOOK_BYTES {
            return Err(too_large());
        }
    }
    let filename = filename_for(&final_url, disposition.as_deref());

    let bytes = response
        .body_mut()
        .with_config()
        .limit(crate::MAX_BOOK_BYTES)
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => too_large(),
            other => unreachable(url, other),
        })?;

    Ok(Download {
        bytes,
        filename,
        content_type,
        final_url,
    })
}

/// The one agent the crate makes requests with: one user agent string, one
/// redirect policy, one connection pool. Shared with [`crate::translate`] so a
/// second module cannot quietly acquire a second set of manners.
pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .max_redirects(MAX_REDIRECTS)
                .user_agent(USER_AGENT)
                .https_only(false)
                .timeout_connect(Some(Duration::from_secs(30)))
                .build(),
        )
    })
}

fn header(response: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)?
        .to_str()
        .ok()
        .map(str::to_owned)
}

fn unreachable(url: &str, _error: ureq::Error) -> Error {
    Error::Unreachable {
        url: url.to_string(),
    }
}

fn too_large() -> Error {
    Error::TooLarge {
        limit: crate::MAX_BOOK_BYTES / (1024 * 1024),
    }
}

/// Whether an HTML response is a book set in HTML rather than a page about
/// books. `text_of` drops scripts and styles, so a page padded with a hundred
/// kilobytes of analytics does not read as prose.
fn reads_as_prose(html: &str) -> bool {
    let chars = crate::sanitize::text_of(html).chars().count();
    chars >= PROSE_CHARS && links(html).len() * CHARS_PER_LINK <= chars
}

/// Formats worth downloading, best first. HTML is absent on purpose: a
/// catalogue's "read online" link goes to another web page.
const RANKED: [(&str, u8); 12] = [
    ("epub", 0),
    ("epub2", 0),
    ("epub3", 0),
    ("fb2", 1),
    ("fb2z", 1),
    ("fbz", 1),
    ("azw3", 2),
    ("kf8", 2),
    ("azw", 3),
    ("mobi", 3),
    ("prc", 3),
    ("pdf", 4),
];

/// Plain text last: nearly every catalogue offers it, and it is the format
/// that loses the most.
const TEXT_RANK: u8 = 5;

fn rank_of_tokens(tokens: &[String]) -> Option<u8> {
    let mut best: Option<u8> = None;
    for token in tokens {
        let rank = match token.as_str() {
            "txt" | "text" => Some(TEXT_RANK),
            other => RANKED
                .iter()
                .find(|(name, _)| *name == other)
                .map(|(_, rank)| *rank),
        };
        if let Some(rank) = rank {
            best = Some(best.map_or(rank, |current: u8| current.min(rank)));
        }
    }
    best
}

fn rank_of_mime(mime: &str) -> Option<u8> {
    let mime = mime.split(';').next().unwrap_or(mime).trim().to_lowercase();
    Some(match mime.as_str() {
        "application/epub+zip" => 0,
        "application/x-fictionbook+xml" | "application/fb2+zip" | "text/fb2+xml" => 1,
        "application/x-mobi8-ebook" | "application/vnd.amazon.mobi8-ebook" => 2,
        "application/x-mobipocket-ebook" | "application/vnd.amazon.ebook" => 3,
        "application/pdf" => 4,
        "text/plain" => TEXT_RANK,
        _ => return None,
    })
}

/// A link that is not the whole book. These are never followed, whatever
/// format they claim.
fn is_partial(path_tokens: &[String], text: &str) -> bool {
    const WORDS: [&str; 8] = [
        "sample", "samples", "excerpt", "excerpts", "preview", "previews", "extract", "teaser",
    ];
    path_tokens.iter().any(|t| WORDS.contains(&t.as_str()))
        || ["sample", "excerpt", "preview"]
            .iter()
            .any(|word| text.contains(word))
}

/// How much worse than the plain edition this link is. Gutenberg publishes the
/// same book with and without illustrations; Standard Ebooks publishes a Kobo
/// build and a typographically "advanced" one. All of them open, and all of
/// them are the second choice.
fn penalty(path_tokens: &[String], text: &str) -> u32 {
    let mut penalty = 0;
    for token in path_tokens {
        penalty += match token.as_str() {
            "images" => 3,
            "kepub" | "advanced" => 4,
            _ => 0,
        };
    }
    if text.contains("with images") {
        penalty += 3;
    }
    penalty
}

struct Link {
    href: String,
    text: String,
    mime: Option<String>,
}

/// Anchors and `<link rel="alternate">` elements, in document order.
///
/// A scanner, not a parser. Catalogue pages are hand-written HTML with
/// unclosed tags and stray `<` in them; a real parse would not find more links
/// and could find fewer.
fn links(html: &str) -> Vec<Link> {
    let mut out = Vec::new();
    let mut pos = 0usize;

    while let Some(offset) = html[pos..].find('<') {
        let start = pos + offset;
        let after = &html[start + 1..];

        if let Some(comment) = after.strip_prefix("!--") {
            pos = match comment.find("-->") {
                Some(end) => start + 4 + end + 3,
                None => html.len(),
            };
            continue;
        }

        let closing = after.starts_with('/');
        let body = &after[usize::from(closing)..];
        if !body.starts_with(|c: char| c.is_ascii_alphabetic()) {
            pos = start + 1;
            continue;
        }

        let gt = tag_end(after);
        let tag = &after[usize::from(closing)..gt];
        let end = (start + 1 + gt + 1).min(html.len());
        let name_len = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_len].to_ascii_lowercase();
        pos = end;

        if closing {
            continue;
        }
        // Script bodies are full of quoted markup that is not on the page.
        if name == "script" || name == "style" {
            pos = match close_of(html, end, &name) {
                Some(at) => at,
                None => html.len(),
            };
            continue;
        }
        if name != "a" && name != "link" {
            continue;
        }

        let attrs = attributes(&tag[name_len..]);
        let Some(href) = attrs
            .iter()
            .find(|(n, _)| n == "href")
            .map(|(_, v)| v.clone())
        else {
            continue;
        };
        let mime = attrs
            .iter()
            .find(|(n, _)| n == "type")
            .map(|(_, v)| v.clone());
        let text = if name == "a" {
            let close = close_of(html, end, "a").unwrap_or(html.len());
            strip_tags(&html[end..close])
        } else {
            attrs
                .iter()
                .find(|(n, _)| n == "title")
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };

        out.push(Link { href, text, mime });
    }
    out
}

/// Index of the `>` closing a tag, or the length of the input. Attribute
/// values may contain `>`.
fn tag_end(after: &str) -> usize {
    let bytes = after.as_bytes();
    let mut quote = 0u8;
    for (index, &byte) in bytes.iter().enumerate() {
        if quote != 0 {
            if byte == quote {
                quote = 0;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = byte;
        } else if byte == b'>' {
            return index;
        }
    }
    bytes.len()
}

fn close_of(html: &str, from: usize, name: &str) -> Option<usize> {
    let bytes = html.as_bytes();
    let needle = name.as_bytes();
    let mut at = from;
    while at + 2 + needle.len() <= bytes.len() {
        if bytes[at] == b'<'
            && bytes[at + 1] == b'/'
            && bytes[at + 2..at + 2 + needle.len()].eq_ignore_ascii_case(needle)
        {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn strip_tags(fragment: &str) -> String {
    let mut out = String::with_capacity(fragment.len());
    let mut in_tag = false;
    for ch in fragment.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    unescape(&out)
}

fn attributes(attrs: &str) -> Vec<(String, String)> {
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
        let name = attrs[start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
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
                value = unescape(&attrs[from..i]);
                i += 1;
            } else {
                let from = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = unescape(&attrs[from..i]);
            }
        }
        out.push((name, value));
    }
    out
}

/// The references that actually turn up inside attribute values.
fn unescape(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    value
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

struct Address {
    scheme: String,
    authority: String,
    /// Everything from the first `/`, including any query and fragment.
    path: String,
}

/// Split an `http`/`https` address. Anything else is not an address we fetch.
fn address(url: &str) -> Option<Address> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return None;
    }
    let path = &rest[end..];
    Some(Address {
        scheme,
        authority: authority.to_string(),
        path: if path.is_empty() {
            "/".to_string()
        } else {
            path.to_string()
        },
    })
}

/// Resolve a link against the page it was found on. Returns `None` for links
/// that lead somewhere we do not fetch: `mailto:`, `javascript:`, `data:`.
fn join(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    let href = href.split('#').next().unwrap_or(href);
    if href.is_empty() {
        return None;
    }

    if let Some(scheme) = scheme_of(href) {
        return match scheme.as_str() {
            "http" | "https" => Some(href.to_string()),
            _ => None,
        };
    }

    let base = address(base)?;
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{}://{}", base.scheme, rest));
    }

    let (path, query) = match href.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (href, None),
    };
    let resolved = if path.starts_with('/') {
        normalise(path)
    } else {
        let base_path = base.path.split(['?', '#']).next().unwrap_or("/");
        let directory = &base_path[..=base_path.rfind('/').unwrap_or(0)];
        normalise(&format!("{directory}{path}"))
    };

    Some(match query {
        Some(query) => format!("{}://{}{}?{}", base.scheme, base.authority, resolved, query),
        None => format!("{}://{}{}", base.scheme, base.authority, resolved),
    })
}

/// The scheme of an absolute reference, if it has one. `alice.epub:2` is not a
/// scheme, so the run before the colon must look like one.
fn scheme_of(href: &str) -> Option<String> {
    let colon = href.find(':')?;
    let head = &href[..colon];
    let mut chars = head.chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    Some(head.to_ascii_lowercase())
}

fn normalise(path: &str) -> String {
    let trailing = path.ends_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segments.join("/"));
    if trailing && !segments.is_empty() {
        out.push('/');
    }
    out
}

/// The `filename*` parameter if the header has one, else `filename`. Neither
/// is trusted to be a bare name; [`usable_name`] settles that.
fn disposition_filename(header: &str) -> Option<String> {
    let mut plain = None;
    for parameter in split_parameters(header) {
        let Some((key, value)) = parameter.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                if let Some(decoded) = extended_value(value.trim()) {
                    return Some(decoded);
                }
            }
            "filename" if plain.is_none() => plain = Some(unquote(value.trim())),
            _ => {}
        }
    }
    plain
}

fn split_parameters(header: &str) -> Vec<&str> {
    let bytes = header.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (index, &byte) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        } else if byte == b';' && !quoted {
            out.push(&header[start..index]);
            start = index + 1;
        }
    }
    out.push(&header[start..]);
    out
}

fn unquote(value: &str) -> String {
    let Some(inner) = value
        .strip_prefix('"')
        .map(|rest| rest.strip_suffix('"').unwrap_or(rest))
    else {
        return value.to_string();
    };
    let mut out = String::with_capacity(inner.len());
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            out.push(ch);
        }
    }
    out
}

/// RFC 5987 `charset'language'percent-encoded`. Only the two charsets the RFC
/// allows are honoured; anything else is not a name we can trust.
fn extended_value(value: &str) -> Option<String> {
    let (charset, rest) = value.split_once('\'')?;
    let (_language, encoded) = rest.split_once('\'')?;
    let bytes: Vec<u8> = percent_encoding::percent_decode_str(encoded).collect();
    match charset.trim().to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => String::from_utf8(bytes).ok(),
        "iso-8859-1" | "latin1" => {
            let (text, _, _) = encoding_rs::WINDOWS_1252.decode(&bytes);
            Some(text.into_owned())
        }
        _ => None,
    }
}

/// Reduce a claimed filename to something that can only ever name a file. Path
/// separators do not survive: a header may say `../../etc/passwd`, and what we
/// keep of that is `passwd`.
fn usable_name(raw: &str) -> Option<String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let name: String = last.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    Some(name.to_string())
}

fn url_filename(url: &str) -> Option<String> {
    let path = match url.split_once("://") {
        Some((_, rest)) => match rest.find(['/', '?', '#']) {
            Some(at) => &rest[at..],
            None => "",
        },
        None => url,
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    let segment = path.rsplit('/').find(|part| !part.is_empty())?;
    let decoded = percent_encoding::percent_decode_str(segment)
        .decode_utf8()
        .map(|text| text.into_owned())
        .unwrap_or_else(|_| segment.to_string());
    usable_name(&decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The download table of a Project Gutenberg landing page, with the
    /// surrounding navigation that makes it a page rather than a book.
    const GUTENBERG: &str = r#"
<!DOCTYPE html>
<html lang="en"><head>
<title>Alice's Adventures in Wonderland by Lewis Carroll</title>
<link rel="canonical" href="https://www.gutenberg.org/ebooks/11">
</head><body>
<nav><a href="/">Home</a> <a href="/ebooks/">Books</a>
<a href="/help/mobile_reading.html">Mobile reading</a></nav>
<h1>Alice's Adventures in Wonderland</h1>
<table class="files"><tbody>
<tr><td><a href="/ebooks/11.html.images" type="text/html">Read online (web)</a></td></tr>
<tr><td><a href="/ebooks/11.epub3.images" type="application/epub+zip">EPUB3 (E-readers incl. Send-to-Kindle)</a></td></tr>
<tr><td><a href="/ebooks/11.epub.images" type="application/epub+zip">EPUB (older E-readers)</a></td></tr>
<tr><td><a href="/ebooks/11.epub.noimages" type="application/epub+zip">EPUB (no images, older E-readers)</a></td></tr>
<tr><td><a href="/ebooks/11.kf8.images" type="application/x-mobipocket-ebook">Kindle</a></td></tr>
<tr><td><a href="/ebooks/11.txt.utf-8" type="text/plain; charset=utf-8">Plain Text UTF-8</a></td></tr>
<tr><td><a href="/files/11/">More Files…</a></td></tr>
</tbody></table>
<footer><a href="/policy/privacy_policy.html">Privacy policy</a></footer>
</body></html>
"#;

    /// A Standard Ebooks book page: the plain EPUB alongside the Kobo and
    /// "advanced" builds of the same text.
    const STANDARD_EBOOKS: &str = r#"
<!DOCTYPE html>
<html><body>
<section id="download">
<ul>
<li><a href="/ebooks/lewis-carroll/alices-adventures-in-wonderland/downloads/lewis-carroll_alices-adventures-in-wonderland.epub" class="epub">Compatible epub</a></li>
<li><a href="/ebooks/lewis-carroll/alices-adventures-in-wonderland/downloads/lewis-carroll_alices-adventures-in-wonderland.kepub.epub" class="kobo">Kobo Kepub epub</a></li>
<li><a href="/ebooks/lewis-carroll/alices-adventures-in-wonderland/downloads/lewis-carroll_alices-adventures-in-wonderland_advanced.epub" class="epub">Advanced epub</a></li>
<li><a href="/ebooks/lewis-carroll/alices-adventures-in-wonderland/downloads/lewis-carroll_alices-adventures-in-wonderland.azw3" class="amazon">Amazon Kindle azw3</a></li>
</ul>
</section>
<a href="https://github.com/standardebooks/lewis-carroll_alices-adventures-in-wonderland">Source</a>
</body></html>
"#;

    fn resolve(html: &str, base: &str) -> Option<String> {
        resolve_book_link(html, base)
    }

    #[test]
    fn a_gutenberg_page_yields_the_plain_epub() {
        assert_eq!(
            resolve(GUTENBERG, "https://www.gutenberg.org/ebooks/11"),
            Some("https://www.gutenberg.org/ebooks/11.epub.noimages".to_string()),
            "the illustrated builds are duplicates of the same book"
        );
    }

    #[test]
    fn a_standard_ebooks_page_yields_the_compatible_epub() {
        assert_eq!(
            resolve(
                STANDARD_EBOOKS,
                "https://standardebooks.org/ebooks/lewis-carroll/alices-adventures-in-wonderland"
            ),
            Some(
                "https://standardebooks.org/ebooks/lewis-carroll/alices-adventures-in-wonderland\
                 /downloads/lewis-carroll_alices-adventures-in-wonderland.epub"
                    .to_string()
            )
        );
    }

    #[test]
    fn formats_are_taken_in_order_of_preference() {
        let page = |body: &str| format!("<html><body>{body}</body></html>");
        let base = "https://example.org/book/";
        let cases = [
            ("<a href='b.pdf'>p</a><a href='b.epub'>e</a>", "b.epub"),
            ("<a href='b.pdf'>p</a><a href='b.fb2'>f</a>", "b.fb2"),
            ("<a href='b.mobi'>m</a><a href='b.azw3'>a</a>", "b.azw3"),
            ("<a href='b.pdf'>p</a><a href='b.mobi'>m</a>", "b.mobi"),
            ("<a href='b.txt'>t</a><a href='b.pdf'>p</a>", "b.pdf"),
            ("<a href='b.txt'>t</a>", "b.txt"),
        ];
        for (body, expected) in cases {
            assert_eq!(
                resolve(&page(body), base),
                Some(format!("https://example.org/book/{expected}")),
                "{body}"
            );
        }
    }

    #[test]
    fn samples_and_excerpts_are_never_the_book() {
        let html = r#"<a href="/d/alice-sample.epub">Sample chapter</a>
                      <a href="/d/alice-excerpt.epub">Excerpt</a>
                      <a href="/d/preview.epub">Read a preview</a>
                      <a href="/d/alice.pdf">Full book</a>"#;
        assert_eq!(
            resolve(html, "https://example.org/b/1"),
            Some("https://example.org/d/alice.pdf".to_string())
        );
    }

    #[test]
    fn a_sample_label_disqualifies_an_otherwise_plain_link() {
        let html = r#"<a href="/d/alice.epub">Download a sample</a>
                      <a href="/d/alice.mobi">Download</a>"#;
        assert_eq!(
            resolve(html, "https://example.org/b/1"),
            Some("https://example.org/d/alice.mobi".to_string())
        );
    }

    #[test]
    fn relative_links_resolve_against_the_page() {
        let base = "https://example.org/books/carroll/alice/index.html";
        let cases = [
            (
                "alice.epub",
                "https://example.org/books/carroll/alice/alice.epub",
            ),
            (
                "./alice.epub",
                "https://example.org/books/carroll/alice/alice.epub",
            ),
            (
                "../alice.epub",
                "https://example.org/books/carroll/alice.epub",
            ),
            (
                "../../d/alice.epub",
                "https://example.org/books/d/alice.epub",
            ),
            ("/d/alice.epub", "https://example.org/d/alice.epub"),
            (
                "//other.example/d/alice.epub",
                "https://other.example/d/alice.epub",
            ),
            (
                "https://cdn.example/alice.epub",
                "https://cdn.example/alice.epub",
            ),
            (
                "alice.epub#start",
                "https://example.org/books/carroll/alice/alice.epub",
            ),
        ];
        for (href, expected) in cases {
            let html = format!("<a href=\"{href}\">Download</a>");
            assert_eq!(resolve(&html, base), Some(expected.to_string()), "{href}");
        }
    }

    #[test]
    fn a_directory_base_keeps_its_last_segment() {
        assert_eq!(
            resolve(
                "<a href='alice.epub'>d</a>",
                "https://example.org/books/alice/"
            ),
            Some("https://example.org/books/alice/alice.epub".to_string())
        );
        assert_eq!(
            resolve("<a href='alice.epub'>d</a>", "https://example.org"),
            Some("https://example.org/alice.epub".to_string())
        );
    }

    #[test]
    fn schemes_we_do_not_fetch_are_skipped() {
        let html = r#"<a href="mailto:librarian@example.org">Email</a>
                      <a href="javascript:download('epub')">EPUB</a>
                      <a href="ftp://example.org/alice.epub">FTP</a>
                      <a href="data:application/epub+zip;base64,UEsDBA==">Inline</a>
                      <a href="http://example.org/alice.epub">Plain HTTP</a>"#;
        assert_eq!(
            resolve(html, "https://example.org/b"),
            Some("http://example.org/alice.epub".to_string())
        );
    }

    #[test]
    fn a_link_with_no_extension_is_placed_by_its_type_or_its_words() {
        assert_eq!(
            resolve(
                r#"<a href="/download?id=7" type="application/epub+zip">Download</a>"#,
                "https://example.org/b/7"
            ),
            Some("https://example.org/download?id=7".to_string())
        );
        assert_eq!(
            resolve(
                r#"<a href="/get/9182">Download EPUB</a>"#,
                "https://example.org/b/9182"
            ),
            Some("https://example.org/get/9182".to_string())
        );
    }

    #[test]
    fn a_format_in_the_query_string_counts() {
        assert_eq!(
            resolve(
                r#"<a href="/download.php?book=11&amp;format=epub">Download</a>"#,
                "https://example.org/b/11"
            ),
            Some("https://example.org/download.php?book=11&format=epub".to_string()),
            "&amp; in an href is an ampersand"
        );
    }

    #[test]
    fn an_alternate_link_element_is_a_candidate() {
        let html = r#"<html><head>
            <link rel="alternate" type="application/epub+zip" href="/d/alice.epub">
            </head><body><a href="/about">About</a></body></html>"#;
        assert_eq!(
            resolve(html, "https://example.org/b/1"),
            Some("https://example.org/d/alice.epub".to_string())
        );
    }

    #[test]
    fn a_page_with_no_book_on_it_resolves_to_nothing() {
        let html = r#"<html><body><h1>Search results</h1>
            <a href="/ebooks/11">Alice's Adventures in Wonderland</a>
            <a href="/ebooks/12">Through the Looking-Glass</a>
            <a href="/help/mobile_reading.html">Mobile reading</a>
            <a href="/policy/privacy_policy.html">Privacy</a>
            </body></html>"#;
        assert_eq!(
            resolve(html, "https://www.gutenberg.org/ebooks/search/"),
            None
        );
        assert_eq!(resolve("", "https://example.org/"), None);
        assert_eq!(resolve("<p>nothing here</p>", "https://example.org/"), None);
    }

    #[test]
    fn links_inside_scripts_are_not_links() {
        let html = r#"<script>var t = '<a href="/tracker/pixel.epub">x</a>';</script>
                      <a href="/d/alice.pdf">Book</a>"#;
        assert_eq!(
            resolve(html, "https://example.org/b"),
            Some("https://example.org/d/alice.pdf".to_string())
        );
    }

    #[test]
    fn the_first_of_two_equal_links_wins() {
        let html = r#"<a href="/mirror-a/alice.epub">Mirror A</a>
                      <a href="/mirror-b/alice.epub">Mirror B</a>"#;
        assert_eq!(
            resolve(html, "https://example.org/b"),
            Some("https://example.org/mirror-a/alice.epub".to_string())
        );
    }

    #[test]
    fn malformed_markup_does_not_panic() {
        for html in [
            "<a href=",
            "<a href=\"unterminated>Download epub",
            "<<<>>><a",
            "<!-- <a href='alice.epub'>",
            "<a href='alice.epub'>unclosed",
            "\u{1F4D6}<a href='книга.epub'>Скачать</a>",
            "<a href='alice.epub'",
        ] {
            let _ = resolve(html, "https://example.org/b/1");
        }
        assert_eq!(
            resolve("<a href='alice.epub'>unclosed", "https://example.org/b/1"),
            Some("https://example.org/b/alice.epub".to_string())
        );
    }

    #[test]
    fn a_base_that_is_not_an_address_resolves_only_absolute_links() {
        assert_eq!(resolve("<a href='alice.epub'>d</a>", "not a url"), None);
        assert_eq!(
            resolve(
                "<a href='https://example.org/alice.epub'>d</a>",
                "not a url"
            ),
            Some("https://example.org/alice.epub".to_string())
        );
    }

    #[test]
    fn the_url_segment_names_the_file() {
        assert_eq!(
            filename_for("https://example.org/d/alice.epub", None),
            "alice.epub"
        );
        assert_eq!(
            filename_for("https://example.org/d/alice.epub?token=9#p2", None),
            "alice.epub"
        );
        assert_eq!(
            filename_for("https://example.org/d/alice%20in%20wonderland.epub", None),
            "alice in wonderland.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d/%D0%BA%D0%BD%D0%B8%D0%B3%D0%B0.fb2",
                None
            ),
            "книга.fb2"
        );
        assert_eq!(
            filename_for("https://example.org/ebooks/11.epub.noimages", None),
            "11.epub.noimages"
        );
        assert_eq!(filename_for("https://example.org/d/", None), "d");
    }

    #[test]
    fn an_address_with_no_path_falls_back() {
        assert_eq!(filename_for("https://example.org", None), "download");
        assert_eq!(filename_for("https://example.org/", None), "download");
        assert_eq!(filename_for("", None), "download");
    }

    #[test]
    fn a_content_disposition_filename_wins_over_the_url() {
        assert_eq!(
            filename_for(
                "https://example.org/download.php?id=11",
                Some("attachment; filename=\"alice.epub\"")
            ),
            "alice.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/download.php?id=11",
                Some("attachment; filename=alice.epub")
            ),
            "alice.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/download.php?id=11",
                Some("inline; filename=\"Alice's Adventures.epub\"; size=1024")
            ),
            "Alice's Adventures.epub"
        );
    }

    #[test]
    fn the_extended_parameter_is_preferred_and_decoded() {
        assert_eq!(
            filename_for(
                "https://example.org/d",
                Some("attachment; filename=\"alice.epub\"; filename*=UTF-8''alice%20in%20wonderland.epub")
            ),
            "alice in wonderland.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d",
                Some("attachment; filename*=UTF-8''%D0%BA%D0%BD%D0%B8%D0%B3%D0%B0.fb2")
            ),
            "книга.fb2"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d",
                Some("attachment; filename*=iso-8859-1'en'na%EFve.epub")
            ),
            "naïve.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d/fallback.epub",
                Some("attachment; filename*=x-unknown''broken.epub"),
            ),
            "fallback.epub",
            "a charset we cannot decode is not a name"
        );
    }

    #[test]
    fn separators_never_survive_into_a_filename() {
        for header in [
            "attachment; filename=\"../../etc/passwd\"",
            "attachment; filename=\"/etc/passwd\"",
            "attachment; filename=\"C:\\\\Windows\\\\passwd\"",
            "attachment; filename*=UTF-8''..%2F..%2Fetc%2Fpasswd",
        ] {
            let name = filename_for("https://example.org/d/book.epub", Some(header));
            assert!(!name.contains('/'), "{header} gave {name}");
            assert!(!name.contains('\\'), "{header} gave {name}");
            assert_eq!(name, "passwd", "{header}");
        }
        assert_eq!(
            filename_for(
                "https://example.org/d/book.epub",
                Some("attachment; filename=\"..\"")
            ),
            "book.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d/book.epub",
                Some("attachment; filename=\"\"")
            ),
            "book.epub"
        );
    }

    #[test]
    fn a_disposition_with_no_filename_leaves_the_url_in_charge() {
        assert_eq!(
            filename_for("https://example.org/d/alice.epub", Some("attachment")),
            "alice.epub"
        );
        assert_eq!(
            filename_for("https://example.org/d/alice.epub", Some("")),
            "alice.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d/alice.epub",
                Some("attachment; size=12")
            ),
            "alice.epub"
        );
    }

    #[test]
    fn a_semicolon_inside_a_quoted_filename_is_not_a_separator() {
        assert_eq!(
            filename_for(
                "https://example.org/d",
                Some("attachment; filename=\"alice; or, wonderland.epub\"")
            ),
            "alice; or, wonderland.epub"
        );
        assert_eq!(
            filename_for(
                "https://example.org/d",
                Some("attachment; filename=\"say \\\"alice\\\".epub\"")
            ),
            "say \"alice\".epub"
        );
    }

    #[test]
    fn a_download_url_is_rejected_before_it_is_fetched() {
        for url in [
            "file:///etc/passwd",
            "ftp://example.org/alice.epub",
            "javascript:alert(1)",
            "example.org/alice.epub",
            "",
            "https://",
        ] {
            assert!(
                matches!(download(url), Err(Error::Unreachable { .. })),
                "{url} was not refused"
            );
        }
    }

    #[test]
    fn prose_is_told_from_navigation() {
        let chapter = format!(
            "<html><body><h1>Chapter I</h1>{}</body></html>",
            "<p>Alice was beginning to get very tired of sitting by her sister on the bank.</p>"
                .repeat(80)
        );
        assert!(reads_as_prose(&chapter));
        assert!(!reads_as_prose(GUTENBERG));
        assert!(!reads_as_prose(""));

        let padded = format!(
            "<html><head><script>{}</script></head><body><p>short</p></body></html>",
            "var filler = 'x';".repeat(1000)
        );
        assert!(!reads_as_prose(&padded), "scripts are not prose");
    }
}
