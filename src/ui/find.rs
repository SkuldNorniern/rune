//! Find in page: a field over the page that marks the text runs it matches.

use aurea::render::Font;

use super::text_input::TextInput;

/// A match, in page content coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The find bar while it is open.
#[derive(Default)]
pub struct Find {
    pub input: TextInput,
    /// The match the page is scrolled to.
    pub current: usize,
    /// The matches on the selected page, refreshed as the page changes.
    pub matches: Vec<Match>,
}

/// The matches of `query` among text runs given as `(text, x, y, size)`.
/// ASCII letters match in either case; other text, Korean included, must
/// match exactly. Every occurrence in a run is a match.
pub fn find_matches<'a>(
    runs: impl IntoIterator<Item = (&'a str, f32, f32, f32)>,
    query: &str,
    family: &str,
) -> Vec<Match> {
    if query.is_empty() {
        return Vec::new();
    }
    // ASCII lowercasing keeps every byte offset, so offsets found in it index the original text.
    let needle = query.to_ascii_lowercase();
    let mut found = Vec::new();
    for (text, x, y, size) in runs {
        let font = Font::new(family, size);
        let haystack = text.to_ascii_lowercase();
        let mut from = 0;
        while let Some(at) = haystack[from..].find(&needle) {
            let start = from + at;
            let end = start + needle.len();
            found.push(Match {
                x: x + width(text, 0, start, &font),
                y: y - size * 0.8,
                width: width(text, start, end, &font),
                height: size * 1.2,
            });
            from = end;
        }
    }
    found
}

/// The advance of `text[from..to]`, or 0 when it cannot be shaped.
fn width(text: &str, from: usize, to: usize, font: &Font) -> f32 {
    if from == to {
        return 0.0;
    }
    aurea::render::shape_text(&text[from..to], font).map_or(0.0, |shaped| shaped.width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_matches_ignore_case_and_every_occurrence_counts() {
        let runs = [("Rust and rust", 10.0, 20.0, 16.0), ("nothing here", 0.0, 0.0, 16.0)];
        let found = find_matches(runs, "RUST", "sans-serif");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].x, 10.0);
        assert!(found[1].x > found[0].x);
        assert!(found.iter().all(|m| m.y < 20.0 && m.height > 0.0));
    }

    #[test]
    fn korean_text_matches_exactly() {
        let found = find_matches([("검색 결과 페이지", 0.0, 0.0, 16.0)], "결과", "sans-serif");
        assert_eq!(found.len(), 1);
        assert!(find_matches([("검색", 0.0, 0.0, 16.0)], "결과", "sans-serif").is_empty());
    }

    #[test]
    fn an_empty_query_finds_nothing() {
        assert!(find_matches([("abc", 0.0, 0.0, 16.0)], "", "sans-serif").is_empty());
    }
}
