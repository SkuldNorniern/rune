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

/// Resolves a link's `href` against the page it is on. `None` for links
/// that do not load a page here: fragments of the same page, `javascript:`,
/// `mailto:` and the like.
pub fn resolve_link(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    if let Some((scheme, _)) = href.split_once(':')
        && !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        let scheme = scheme.to_ascii_lowercase();
        return (scheme == "http" || scheme == "https").then(|| href.to_string());
    }
    let (scheme, rest) = base.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = format!("{scheme}://{}", &rest[..authority_end]);
    if let Some(network) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{network}"));
    }
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    let path = rest[authority_end..].split(['?', '#']).next().unwrap_or("");
    if href.starts_with('?') {
        let path = if path.is_empty() { "/" } else { path };
        return Some(format!("{origin}{path}{href}"));
    }
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    Some(format!(
        "{origin}{}",
        normalize_path(&format!("{dir}{href}"))
    ))
}

/// Removes `.` and `..` segments from an absolute path, keeping any query.
fn normalize_path(path: &str) -> String {
    let (path, query) = match path.find(['?', '#']) {
        Some(i) => path.split_at(i),
        None => (path, ""),
    };
    let mut out: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    for (i, segment) in segments.iter().enumerate() {
        match *segment {
            "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
        // A trailing `.` or `..` still names a directory.
        if i + 1 == segments.len() && (*segment == "." || *segment == "..") {
            out.push("");
        }
    }
    format!("/{}{query}", out.join("/"))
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
    fn links_resolve_against_their_page() {
        let base = "https://a.com/docs/guide/intro.html?x=1";
        let cases = [
            ("https://b.org/", Some("https://b.org/")),
            ("//cdn.a.com/x.js", Some("https://cdn.a.com/x.js")),
            ("/about", Some("https://a.com/about")),
            ("next.html", Some("https://a.com/docs/guide/next.html")),
            ("../api/", Some("https://a.com/docs/api/")),
            ("./img/../more", Some("https://a.com/docs/guide/more")),
            ("..", Some("https://a.com/docs/")),
            (
                "?page=2",
                Some("https://a.com/docs/guide/intro.html?page=2"),
            ),
            ("#top", None),
            ("javascript:void(0)", None),
            ("mailto:me@a.com", None),
            ("", None),
        ];
        for (href, want) in cases {
            assert_eq!(resolve_link(base, href).as_deref(), want, "{href}");
        }
        assert_eq!(
            resolve_link("http://h.com", "x").as_deref(),
            Some("http://h.com/x")
        );
    }

    #[test]
    fn blank_input_is_nothing() {
        assert_eq!(resolve("   "), None);
    }
}
