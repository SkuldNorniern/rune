//! Omnibox suggestions: open tabs that match, then remembered pages, then a
//! search row. Pure data here; drawing and keys live in the window code.

use crate::browser::TabId;
use crate::storage::history::Entry;

/// Most open tabs listed, and most remembered pages listed.
const TABS: usize = 4;
const VISITS: usize = 5;

/// What choosing a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Switch to an open tab.
    Tab(TabId),
    /// Go to a remembered page.
    Visit(String),
    /// Search for the text as typed (or open it as an address).
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub pick: Pick,
    /// The page's title, or the address when there is none.
    pub title: String,
    /// Shown dim after the title: the host, or what the row is.
    pub detail: String,
    /// The page address, for the icon of a remembered page.
    pub url: String,
}

/// The rows for `query`. Empty when there is nothing typed.
/// `tabs` are the open tabs of the current workspace: id, title, address.
pub fn rows(query: &str, tabs: &[(TabId, String, String)], visits: &[Entry]) -> Vec<Row> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    let hit = |title: &str, url: &str| title.to_lowercase().contains(&needle) || url.to_lowercase().contains(&needle);
    let mut out = Vec::new();
    let mut listed = Vec::new();
    for (id, title, url) in tabs.iter().filter(|(_, t, u)| hit(t, u)).take(TABS) {
        listed.push(url.clone());
        out.push(Row {
            pick: Pick::Tab(*id),
            title: shown_title(title, url),
            detail: host(url).to_string(),
            url: url.clone(),
        });
    }
    for entry in visits.iter().filter(|e| !listed.contains(&e.url)).take(VISITS) {
        out.push(Row {
            pick: Pick::Visit(entry.url.clone()),
            title: shown_title(&entry.title, &entry.url),
            detail: host(&entry.url).to_string(),
            url: entry.url.clone(),
        });
    }
    out.push(Row {
        pick: Pick::Search,
        title: query.to_string(),
        detail: String::new(),
        url: String::new(),
    });
    out
}

fn shown_title(title: &str, url: &str) -> String {
    if title.is_empty() { url.to_string() } else { title.to_string() }
}

/// The host of a URL, or the URL itself when it has none.
pub fn host(url: &str) -> &str {
    let Some((_, rest)) = url.split_once("://") else {
        return url;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = authority.rsplit('@').next().unwrap_or(authority);
    host.split(':').next().filter(|h| !h.is_empty()).unwrap_or(url)
}

/// The byte range of the first case-blind match of `query` in `text`, if any.
/// Compared char by char, so the range is valid for `text`.
pub fn matched_span(text: &str, query: &str) -> Option<(usize, usize)> {
    let needle: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return None;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for start in 0..chars.len() {
        let mut matched = 0;
        let mut at = start;
        let mut ok = true;
        while matched < needle.len() {
            let Some(&(_, c)) = chars.get(at) else {
                ok = false;
                break;
            };
            for lower in c.to_lowercase() {
                if matched >= needle.len() || needle[matched] != lower {
                    ok = false;
                    break;
                }
                matched += 1;
            }
            if !ok {
                break;
            }
            at += 1;
        }
        if ok {
            let begin = chars[start].0;
            let end = chars.get(at).map_or(text.len(), |&(i, _)| i);
            return Some((begin, end));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(url: &str, title: &str) -> Entry {
        Entry { url: url.into(), title: title.into(), last: 1, count: 1 }
    }

    #[test]
    fn nothing_typed_gives_no_rows() {
        assert!(rows("  ", &[], &[]).is_empty());
    }

    #[test]
    fn tabs_then_visits_then_search() {
        let tabs = [(TabId::new(1), "Rust Book".to_string(), "https://doc.rust-lang.org/book/".to_string())];
        let visits = [visit("https://doc.rust-lang.org/book/", "Rust Book"), visit("https://news.test/rust", "")];
        let out = rows("rust", &tabs, &visits);
        assert_eq!(out[0].pick, Pick::Tab(TabId::new(1)));
        // The page already open is not listed twice.
        assert_eq!(out[1].pick, Pick::Visit("https://news.test/rust".into()));
        assert_eq!(out[1].title, "https://news.test/rust");
        assert_eq!(out.last().map(|r| &r.pick), Some(&Pick::Search));
    }

    #[test]
    fn hosts_drop_scheme_port_and_path() {
        assert_eq!(host("https://user@example.com:8080/a?b#c"), "example.com");
        assert_eq!(host("about:blank"), "about:blank");
    }

    #[test]
    fn matched_part_is_found_case_blind() {
        assert_eq!(matched_span("Rust Book", "BOOK"), Some((5, 9)));
        assert_eq!(matched_span("네이버 뉴스", "뉴스"), Some((10, 16)));
        assert_eq!(matched_span("abc", "z"), None);
    }
}
