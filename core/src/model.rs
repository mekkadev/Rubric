//! The normalised book model.

use serde::{Deserialize, Serialize};

/// `Unknown` is what detection returns when it cannot place a file; it never
/// reaches a parser.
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

    /// Only a fallback: detection matches file content first.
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

    /// Shown as laid out rather than reflowed. The store keeps the original
    /// file for these, because the interface needs it.
    pub fn is_fixed_layout(self) -> bool {
        matches!(self, Format::Pdf | Format::Cbz)
    }

    pub fn document_mime(self) -> Option<&'static str> {
        match self {
            Format::Pdf => Some("application/pdf"),
            Format::Cbz => Some("application/vnd.comicbook+zip"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BookMeta {
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// BCP-47. Drives `lang` on the reading page and thus hyphenation — do not
    /// default this to English.
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub published: Option<String>,
    pub identifier: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Resource {
    /// Unique within a book. Chapter HTML refers to it as `res:<name>` in `src`
    /// attributes.
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

impl Resource {
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

/// Whatever the source treats as one document: an EPUB spine item, an FB2
/// `<section>`, a MOBI part.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    /// Source-stable, used to resolve internal links.
    pub id: String,
    pub title: Option<String>,
    /// Free of scripts, styles, event handlers and remote references by the
    /// time it leaves a parser.
    pub html: String,
}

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
    pub fn char_count(&self) -> usize {
        self.chapters.iter().map(|c| text_length(&c.html)).sum()
    }

    /// A parse with no readable text is a failed parse; callers check this
    /// before storing. Comics are exempt — their pages carry no prose at all.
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

/// Approximate visible length of an HTML fragment: strips tags, does not decode
/// entities. Cheap on purpose — it runs over whole books.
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
    /// A URL, or a filename.
    pub source: String,
    pub has_cover: bool,
    pub progress: Option<Progress>,
}

/// `percent` is of the whole book, 0.0–1.0, not of the chapter.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Progress {
    pub chapter: usize,
    /// Character offset into the chapter's visible text.
    pub offset: usize,
    pub percent: f64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookManifest {
    pub id: String,
    pub meta: BookMeta,
    pub format: Format,
    pub toc: Vec<TocEntry>,
    /// Characters of visible text per chapter.
    pub chapter_lengths: Vec<usize>,
    pub chapter_titles: Vec<Option<String>>,
    pub progress: Option<Progress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkerInk {
    #[default]
    Rubric,
    Ochre,
    Verdigris,
    Azure,
}

pub use self::MarkerInk as Ink;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Highlight {
    pub id: String,
    pub book_id: String,
    pub chapter: usize,
    /// Character offsets into the chapter's visible text.
    pub start: usize,
    pub end: usize,
    /// Denormalised copy of the marked text, so the quotations page needs no
    /// reflow.
    pub text: String,
    pub note: Option<String>,
    /// Absent from a mark sent by an older interface, which means rubric.
    #[serde(default)]
    pub ink: MarkerInk,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub book_id: String,
    pub chapter: usize,
    /// Character offset into the chapter's visible text.
    pub offset: usize,
    /// First words of the page it was placed on.
    pub label: String,
    pub created_at: i64,
}

/// `day` is a Unix day: seconds since the epoch divided by 86,400, in UTC.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LogDay {
    pub day: i64,
    pub minutes: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LogSummary {
    /// Oldest first. Days with no reading are absent, not zero.
    pub days: Vec<LogDay>,
    pub total_minutes: i64,
    pub books_started: usize,
    pub books_finished: usize,
    /// Longest run of consecutive days with any reading.
    pub streak: usize,
}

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

    /// These strings are written into the library file and read by the
    /// interface; changing them breaks both.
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
