//! The normalised book model.
//!
//! Every supported input format is parsed into exactly these types. Nothing
//! downstream — the store, the Tauri commands, the interface — knows or cares
//! which format a book arrived as.

use serde::{Deserialize, Serialize};

/// A format we can read. `Unknown` is what detection returns when it cannot
/// place a file; it never reaches a parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Epub,
    Fb2,
    Mobi,
    Azw3,
    Pdf,
    Txt,
    Html,
    Markdown,
    Unknown,
}

impl Format {
    /// Human label, used in the colophon and the library index.
    pub fn label(self) -> &'static str {
        match self {
            Format::Epub => "EPUB",
            Format::Fb2 => "FictionBook",
            Format::Mobi => "Mobipocket",
            Format::Azw3 => "Kindle KF8",
            Format::Pdf => "PDF",
            Format::Txt => "Plain text",
            Format::Html => "HTML",
            Format::Markdown => "Markdown",
            Format::Unknown => "Unknown",
        }
    }

    /// Extensions that suggest this format. Detection uses content first and
    /// only falls back to these.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Epub => &["epub"],
            Format::Fb2 => &["fb2", "fb2z", "fbz"],
            Format::Mobi => &["mobi", "prc"],
            Format::Azw3 => &["azw3", "azw", "kf8"],
            Format::Pdf => &["pdf"],
            Format::Txt => &["txt", "text"],
            Format::Html => &["html", "htm", "xhtml"],
            Format::Markdown => &["md", "markdown"],
            Format::Unknown => &[],
        }
    }
}

/// Bibliographic metadata. Absent fields stay `None` rather than being
/// invented; the interface is written to look correct with any of them missing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BookMeta {
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// BCP-47 where we can get it. Drives `lang` on the reading page, which in
    /// turn drives hyphenation — do not default this to English.
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub published: Option<String>,
    pub identifier: Option<String>,
}

/// An embedded asset: cover art, an illustration, an inline SVG.
#[derive(Debug, Clone)]
pub struct Resource {
    /// Stable name, unique within a book. Chapter HTML refers to it as
    /// `res:<name>` in `src` attributes.
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

impl Resource {
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

/// One unit of reading. Roughly a chapter, but exactly whatever the source
/// treats as a document: an EPUB spine item, an FB2 `<section>`, a MOBI part.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    /// Source-stable identifier, used to resolve internal links.
    pub id: String,
    pub title: Option<String>,
    /// Sanitised HTML. Guaranteed free of scripts, styles, event handlers and
    /// remote references by the time it leaves a parser.
    pub html: String,
}

/// Table of contents. Nested, because books are.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TocEntry {
    pub title: String,
    /// Index into [`ParsedBook::chapters`].
    pub chapter: usize,
    /// Fragment within the chapter, without the leading `#`.
    pub anchor: Option<String>,
    #[serde(default)]
    pub children: Vec<TocEntry>,
}

/// The output of every parser.
#[derive(Debug, Clone)]
pub struct ParsedBook {
    pub meta: BookMeta,
    pub format: Format,
    pub chapters: Vec<Chapter>,
    pub toc: Vec<TocEntry>,
    pub cover: Option<Resource>,
    pub resources: Vec<Resource>,
}

impl ParsedBook {
    /// Total characters of body text, used for reading-time estimates.
    pub fn char_count(&self) -> usize {
        self.chapters.iter().map(|c| text_length(&c.html)).sum()
    }

    /// A parse that produced no readable text is a failed parse, whatever the
    /// parser thinks. Callers check this before storing.
    pub fn is_empty(&self) -> bool {
        self.chapters.is_empty() || self.char_count() < 32
    }
}

/// Approximate visible text length of an HTML fragment. Cheap on purpose: this
/// runs over whole books.
pub fn text_length(html: &str) -> usize {
    let mut count = 0usize;
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => count += 1,
            _ => {}
        }
    }
    count
}

/// What the library index displays for one book.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookSummary {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub format: Format,
    pub language: Option<String>,
    pub chapter_count: usize,
    pub char_count: usize,
    /// Unix seconds.
    pub added_at: i64,
    /// Where it came from: a URL, or a filename.
    pub source: String,
    pub has_cover: bool,
    pub progress: Option<Progress>,
}

/// Where the reader stopped. `percent` is of the whole book, 0.0–1.0.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Progress {
    pub chapter: usize,
    /// Character offset within the chapter's text.
    pub offset: usize,
    pub percent: f64,
    pub updated_at: i64,
}

/// Everything the reading view needs to open a book, minus the prose itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookManifest {
    pub id: String,
    pub meta: BookMeta,
    pub format: Format,
    pub toc: Vec<TocEntry>,
    /// Per-chapter text length, so the reader can estimate remaining time
    /// without loading every chapter.
    pub chapter_lengths: Vec<usize>,
    pub chapter_titles: Vec<Option<String>>,
    pub progress: Option<Progress>,
}

/// A reader's mark. The only thing in this product allowed to be vermilion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Highlight {
    pub id: String,
    pub book_id: String,
    pub chapter: usize,
    /// Character offsets into the chapter's visible text.
    pub start: usize,
    pub end: usize,
    /// The marked text itself, stored so the quotations page needs no reflow.
    pub text: String,
    pub note: Option<String>,
    pub created_at: i64,
}

/// One hit from a search, with enough context to typeset a line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub book_id: String,
    pub book_title: String,
    pub chapter: usize,
    pub chapter_title: Option<String>,
    /// Plain text, with the match delimited by `\u{2}` and `\u{3}` so the
    /// interface can mark it without parsing HTML.
    pub excerpt: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_length_ignores_markup() {
        assert_eq!(text_length("<p>abc</p>"), 3);
        assert_eq!(text_length("<p class=\"x\">ab</p><p>c</p>"), 3);
        assert_eq!(text_length("plain"), 5);
    }

    #[test]
    fn empty_parse_is_rejected() {
        let book = ParsedBook {
            meta: BookMeta::default(),
            format: Format::Txt,
            chapters: vec![Chapter {
                id: "1".into(),
                title: None,
                html: "<p>short</p>".into(),
            }],
            toc: vec![],
            cover: None,
            resources: vec![],
        };
        assert!(book.is_empty());
    }
}
