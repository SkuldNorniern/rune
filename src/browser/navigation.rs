//! Turning what the user typed into a URL.

/// The native new-tab page. Shown without starting a web engine.
pub const NEW_TAB_URL: &str = "rune://newtab";

pub const DEFAULT_SEARCH: &str = "https://duckduckgo.com/?q={query}";

/// Pages Rune draws itself.
pub fn is_internal(url: &str) -> bool {
    url.starts_with("rune:")
}

/// Resolves omnibox input to a URL: a URL as typed, a host name given
/// `https://`, or otherwise a search through `search_template`, whose
/// `{query}` is replaced by the encoded input. `None` for blank input.
pub fn resolve_input(input: &str, search_template: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if input.contains("://") || input.starts_with("about:") || input.starts_with("rune:") {
        return Some(input.to_string());
    }
    if looks_like_host(input) {
        return Some(format!("https://{input}"));
    }
    Some(search_template.replace("{query}", &encode_query(input)))
}

fn looks_like_host(input: &str) -> bool {
    if input.contains(char::is_whitespace) {
        return false;
    }
    let host = input.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    host == "localhost" || (host.contains('.') && !host.starts_with('.') && !host.ends_with('.'))
}

/// `application/x-www-form-urlencoded` for a query value.
fn encode_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(input: &str) -> Option<String> {
        resolve_input(input, DEFAULT_SEARCH)
    }

    #[test]
    fn keeps_urls_with_a_scheme() {
        assert_eq!(resolve("http://a.b/c").as_deref(), Some("http://a.b/c"));
        assert_eq!(resolve("rune://newtab").as_deref(), Some("rune://newtab"));
    }

    #[test]
    fn host_names_get_https() {
        assert_eq!(
            resolve("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            resolve(" example.com/a?b ").as_deref(),
            Some("https://example.com/a?b")
        );
        assert_eq!(
            resolve("localhost:8080").as_deref(),
            Some("https://localhost:8080")
        );
    }

    #[test]
    fn everything_else_is_a_search() {
        assert_eq!(
            resolve("rust lang").as_deref(),
            Some("https://duckduckgo.com/?q=rust+lang")
        );
        assert_eq!(
            resolve("러스트").as_deref(),
            Some("https://duckduckgo.com/?q=%EB%9F%AC%EC%8A%A4%ED%8A%B8")
        );
        assert_eq!(
            resolve("a.").as_deref(),
            Some("https://duckduckgo.com/?q=a.")
        );
    }

    #[test]
    fn blank_input_is_nothing() {
        assert_eq!(resolve("   "), None);
    }
}
