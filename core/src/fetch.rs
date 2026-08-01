//! Getting books off the internet.
//!
//! The interface accepts one thing: an address. Whatever a reader pastes should
//! end up as a book if a book is reachable from it — a direct file link, a
//! Project Gutenberg or Standard Ebooks landing page, a redirect chain, a
//! `Content-Disposition` attachment with no extension in the URL.

use crate::Result;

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
pub fn download(_url: &str) -> Result<Download> {
    Err(crate::Error::Unreachable {
        url: _url.to_string(),
    })
}

/// Find the best book file linked from an HTML page.
///
/// Prefer, in order: EPUB, FB2, AZW3, MOBI, PDF, plain text. Ignore links
/// marked as samples, excerpts or "with images" duplicates when a plain
/// alternative exists. Resolve relative links against `base_url`.
pub fn resolve_book_link(_html: &str, _base_url: &str) -> Option<String> {
    None
}

/// Derive a filename from a URL and an optional `Content-Disposition` header.
/// Percent-decodes, strips query strings, and rejects path separators.
pub fn filename_for(_url: &str, _content_disposition: Option<&str>) -> String {
    "download".to_string()
}
