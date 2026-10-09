//! Site icons for system views. The engine decodes the icon in the page and
//! posts its pixels back; any page can post, so the message is checked.

use crate::browser::Favicon;

/// Injected into every main frame.
pub const SCRIPT: &str = include_str!("favicon.js");

/// Reads `rune-favicon <width> <height> <hex rgba>`. `None` for anything
/// else, including icons that are too big or the wrong length.
pub fn parse(message: &str) -> Option<Favicon> {
    let rest = message.strip_prefix("rune-favicon ")?;
    let mut parts = rest.splitn(3, ' ');
    let width: u32 = parts.next()?.parse().ok()?;
    let height: u32 = parts.next()?.parse().ok()?;
    let hex = parts.next()?.as_bytes();
    let (pairs, odd) = hex.as_chunks::<2>();
    if !odd.is_empty() {
        return None;
    }
    let rgba = pairs
        .iter()
        .map(|&[high, low]| Some(nibble(high)? << 4 | nibble(low)?))
        .collect::<Option<Vec<u8>>>()?;
    Favicon::new(width, height, rgba)
}

fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_icon() {
        let icon = parse("rune-favicon 1 2 ff000080 00ff00ff").map(|i| i.rgba.to_vec());
        assert_eq!(icon, None, "spaces inside the pixels are not hex");
        let icon = parse("rune-favicon 1 2 ff00008000ff00ff").expect("icon");
        assert_eq!((icon.width, icon.height), (1, 2));
        assert_eq!(&icon.rgba[..], &[255, 0, 0, 128, 0, 255, 0, 255]);
    }

    #[test]
    fn rejects_wrong_sizes_and_other_messages() {
        assert!(parse("rune-favicon 2 2 ff00ff00").is_none());
        assert!(parse("rune-favicon 1000 1000 00").is_none());
        assert!(parse("hello").is_none());
        assert!(parse("rune-favicon 1 1 zz000000").is_none());
    }
}
