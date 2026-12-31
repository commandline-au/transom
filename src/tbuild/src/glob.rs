//! Path patterns for [split] rules: `*` and `?` stay within one folder,
//! `**` spans any number of folders (including none).

pub fn matches(pattern: &str, path: &str) -> bool {
    let pat: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match_segments(&pat, &segs)
}

fn match_segments(pat: &[&str], segs: &[&str]) -> bool {
    match pat.first() {
        None => segs.is_empty(),
        Some(&"**") => (0..=segs.len()).any(|skip| match_segments(&pat[1..], &segs[skip..])),
        Some(p) => !segs.is_empty() && match_one(p.as_bytes(), segs[0].as_bytes()) && match_segments(&pat[1..], &segs[1..]),
    }
}

fn match_one(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => match_one(&p[1..], s) || (!s.is_empty() && match_one(p, &s[1..])),
        (Some(b'?'), Some(_)) => match_one(&p[1..], &s[1..]),
        (Some(a), Some(b)) if a == b => match_one(&p[1..], &s[1..]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn patterns() {
        assert!(matches("usr/include/**", "usr/include/zlib.h"));
        assert!(matches("usr/include/**", "usr/include/sys/a.h"));
        assert!(!matches("usr/include/**", "usr/lib/libz.so"));
        assert!(matches("usr/lib/*.a", "usr/lib/libz.a"));
        assert!(!matches("usr/lib/*.a", "usr/lib/x/libz.a"));
        assert!(matches("usr/**/*.la", "usr/lib/x/libfoo.la"));
        assert!(matches("usr/share/info/dir", "usr/share/info/dir"));
        assert!(matches("usr/lib/lib?.so", "usr/lib/libz.so"));
    }
}
