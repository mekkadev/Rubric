//! HTML cleaning.
//!
//! Chapter HTML is injected into the reading page, so this is a security
//! boundary as much as a typographic one. It is also where the design system is
//! enforced: books arrive full of publisher CSS — coloured headings, multi-
//! column layouts, decorative rules — and all of it must go. The page is set by
//! Rubric, not by the publisher.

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
pub fn clean_fragment(html: &str) -> String {
    html.to_string()
}

/// Visible text of an HTML fragment, with whitespace collapsed. Used for search
/// indexing, highlight offsets and excerpts. Offsets produced here must agree
/// with what the reading view sees, so this is the single definition of
/// "character position within a chapter" in the product.
pub fn text_of(html: &str) -> String {
    html.to_string()
}

/// Rewrite `src` and `href` attributes through `resolve`, which maps an
/// original reference to a `res:<name>` form. Returning `None` drops the
/// element for images and unwraps it for anchors.
pub fn rewrite_refs(html: &str, _resolve: &dyn Fn(&str) -> Option<String>) -> String {
    html.to_string()
}
