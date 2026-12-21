use scraper::{ElementRef, Html, Selector};

pub fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|e| panic!("invalid CSS selector {css}: {e:?}"))
}

/// Mimics BeautifulSoup `get_text(strip=True)`: strips each text node and
/// concatenates them with no separator.
pub fn text_no_sep(el: &ElementRef<'_>) -> String {
    let mut out = String::new();
    for t in el.text() {
        let trimmed = t.trim();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
        }
    }
    out
}

/// Mimics BeautifulSoup `get_text(" ", strip=True)`.
pub fn text_spaced(el: &ElementRef<'_>) -> String {
    let parts: Vec<&str> = el.text().map(str::trim).filter(|s| !s.is_empty()).collect();
    parts.join(" ")
}

pub fn doc_text_spaced(doc: &Html) -> String {
    let parts: Vec<&str> = doc
        .root_element()
        .text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    parts.join(" ")
}

/// Same as text_no_sep but works on a whole document.
pub fn doc_text_no_sep(doc: &Html) -> String {
    let mut out = String::new();
    for t in doc.root_element().text() {
        let trimmed = t.trim();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
        }
    }
    out
}
