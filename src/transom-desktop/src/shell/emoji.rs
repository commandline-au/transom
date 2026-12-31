//! The emoji panel's list (Windows+.): Unicode's emoji by group, searched by
//! name (emoji.txt, made from Unicode's emoji-test.txt, version 16.0).

const DATA: &str = include_str!("emoji.txt");

pub struct Emoji {
    pub glyph: &'static str,
    pub name: &'static str,
    pub group: usize,
}

/// The groups' names and every emoji, in Unicode's order.
pub fn all() -> (Vec<&'static str>, Vec<Emoji>) {
    let mut groups = Vec::new();
    let mut list = Vec::new();
    for line in DATA.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(g) = line.strip_prefix("= ") {
            groups.push(g);
            continue;
        }
        if let Some((glyph, name)) = line.split_once('\t') {
            list.push(Emoji { glyph, name, group: groups.len().saturating_sub(1) });
        }
    }
    (groups, list)
}

/// Those whose name has every word typed (at a word's start), as Windows'
/// search: "heart" finds red heart and heart with arrow.
pub fn matches(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    query.to_lowercase().split_whitespace().all(|q| words.iter().any(|w| w.starts_with(q)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reads() {
        let (groups, list) = all();
        assert_eq!(groups.first(), Some(&"Smileys & Emotion"));
        assert!(groups.contains(&"Flags"));
        assert!(list.len() > 1800);
        let grin = list.iter().find(|e| e.glyph == "😀").unwrap();
        assert_eq!(grin.name, "grinning face");
        assert_eq!(grin.group, 0);
    }

    #[test]
    fn search_by_word_starts() {
        assert!(matches("red heart", "heart"));
        assert!(matches("red heart", "he re"));
        assert!(!matches("red heart", "art"));
        assert!(matches("thumbs up", "THUMBS"));
    }
}
