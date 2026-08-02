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
    Cbz,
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
            Format::Cbz => "Comic archive",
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
            Format::Cbz => &["cbz"],
            Format::Unknown => &[],
        }
    }

    /// Whether the format is shown as it was laid out rather than reflowed. The
    /// interface needs the original file for these, so the store keeps it.
    pub fn is_fixed_layout(self) -> bool {
        matches!(self, Format::Pdf | Format::Cbz)
    }

    /// Media type of the original file, for the formats we hand back whole.
    pub fn document_mime(self) -> Option<&'static str> {
        match self {
            Format::Pdf => Some("application/pdf"),
            Format::Cbz => Some("application/vnd.comicbook+zip"),
            _ => None,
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
    ///
    /// A comic is the exception: its pages are images and carry no prose at
    /// all, so a page count is the only thing there is to judge it by.
    pub fn is_empty(&self) -> bool {
        if self.chapters.is_empty() {
            return true;
        }
        if self.format == Format::Cbz {
            return false;
        }
        self.char_count() < 32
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

/// The inks a reader may mark in. A scribe kept more than one, and these are
/// the four a rubricator actually had; see DESIGN §3. Named for the pigment,
/// never for a hex code, and the interface itself uses none of them.
///
/// `Rubric` is the default because it is what every mark made before there was
/// a choice was made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkerInk {
    #[default]
    Rubric,
    Ochre,
    Verdigris,
    Azure,
}

/// The same thing under the name the rest of the product uses for it: the
/// interface's type is `MarkerInk`, and at a Rust use site `Ink::Verdigris`
/// reads as what it is. One type, so the two names cannot drift apart.
pub use self::MarkerInk as Ink;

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
    /// The ink it was made in. Absent from a mark sent by an older interface,
    /// which means rubric.
    #[serde(default)]
    pub ink: MarkerInk,
    pub created_at: i64,
}

/// A place kept, as distinct from a passage marked. A bookmark records where
/// the reader wanted to come back to; a [`Highlight`] records what they thought
/// worth keeping. They are stored apart because they are read apart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub book_id: String,
    pub chapter: usize,
    /// Character offset into the chapter's visible text.
    pub offset: usize,
    /// The first words of the page it was placed on, so the list reads.
    pub label: String,
    pub created_at: i64,
}

/// Minutes read on one day. `day` is a Unix day: seconds since the epoch
/// divided by 86,400, in UTC.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LogDay {
    pub day: i64,
    pub minutes: i64,
}

/// The reading log, totalled. Kept as a page of the colophon rather than a
/// dashboard: it answers "how much have I read", not "how am I performing".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LogSummary {
    /// Days with any reading, oldest first. Days with none are absent.
    pub days: Vec<LogDay>,
    pub total_minutes: i64,
    pub books_started: usize,
    pub books_finished: usize,
    /// Longest run of consecutive days with any reading.
    pub streak: usize,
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

    /// The store writes a format's serialised name into the library file and
    /// the interface reads the same strings, so these are load-bearing.
    #[test]
    fn a_format_serialises_as_the_name_both_sides_use() {
        for (format, name) in [
            (Format::Epub, "\"epub\""),
            (Format::Cbz, "\"cbz\""),
            (Format::Unknown, "\"unknown\""),
        ] {
            let written = serde_json::to_string(&format).expect("serialises");
            assert_eq!(written, name);
            let read: Format = serde_json::from_str(name).expect("deserialises");
            assert_eq!(read, format);
        }
    }

    #[test]
    fn the_shown_formats_are_the_ones_kept_whole() {
        assert!(Format::Cbz.is_fixed_layout());
        assert!(Format::Pdf.is_fixed_layout());
        assert!(!Format::Epub.is_fixed_layout());
        assert_eq!(
            Format::Cbz.document_mime(),
            Some("application/vnd.comicbook+zip")
        );
        assert_eq!(Format::Pdf.document_mime(), Some("application/pdf"));
        assert_eq!(Format::Epub.document_mime(), None);
        assert_eq!(Format::Cbz.extensions(), &["cbz"]);
        assert_eq!(Format::Cbz.label(), "Comic archive");
    }

    #[test]
    fn a_comic_is_not_empty_for_having_no_prose() {
        let comic = ParsedBook {
            meta: BookMeta::default(),
            format: Format::Cbz,
            chapters: vec![Chapter {
                id: "p1".into(),
                title: Some("Page 1".into()),
                html: "<img src=\"res:0001-p1.png\">".into(),
            }],
            toc: vec![],
            cover: None,
            resources: vec![],
        };
        assert_eq!(comic.char_count(), 0);
        assert!(!comic.is_empty());

        let mut pageless = comic.clone();
        pageless.chapters.clear();
        assert!(pageless.is_empty());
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
