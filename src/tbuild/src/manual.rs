//! `tbuild manual`: docs/index.html, the user manual, made from the
//! chapters in docs/manual/ (its README.md says how they are written) and
//! the generated list of licences (docs/licences.md). A small Markdown
//! reader: headings, paragraphs, lists, tables, code blocks, and `code`,
//! **bold**, *emphasis* and [links](...) in text; a link to another
//! chapter's file becomes a link within the page.

use crate::util::{Ctx, Paths, R};
use std::fs;

/// The chapters, in order: (file in docs/manual/, title in the contents).
/// licences.md is docs/'s own: `tbuild licences` writes it.
const CHAPTERS: &[(&str, &str)] = &[
    ("install.md", "Starting and installing"),
    ("desktop.md", "The desktop"),
    ("files.md", "Files and drives"),
    ("built-in-apps.md", "The built-in apps"),
    ("windows-programs.md", "Windows programs"),
    ("games.md", "Games"),
    ("linux-apps.md", "Linux apps and the Software app"),
    ("browser.md", "Jalousie, the browser"),
    ("accounts.md", "Accounts and passwords"),
    ("safety.md", "Staying safe"),
    ("updates.md", "Updates"),
    ("devices.md", "Devices"),
    ("network.md", "Network"),
    ("accessibility.md", "Accessibility"),
    ("troubleshooting.md", "When something goes wrong"),
    ("servers.md", "Server roles"),
    ("web-pages.md", "Web pages with Quill"),
    ("organisations.md", "For organisations"),
    ("settings-file.md", "The settings file (system.ini)"),
    ("how-its-protected.md", "How Transom is protected"),
    ("licences.md", "Licences"),
];

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The chapter anchor for a document file name.
fn chapter_id(file: &str) -> String {
    format!("ch-{}", slug(file.trim_end_matches(".md")))
}

/// Inline Markdown: code first (its contents stay as they are), then links,
/// bold and emphasis.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('`') {
        out.push_str(&spans(&rest[..i]));
        let after = &rest[i + 1..];
        match after.find('`') {
            Some(j) => {
                out.push_str(&format!("<code>{}</code>", esc(&after[..j])));
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&spans(&rest[i..]));
                rest = "";
            }
        }
    }
    out.push_str(&spans(rest));
    out
}

fn spans(text: &str) -> String {
    let mut s = esc(text);
    // [text](target)
    let mut out = String::new();
    while let Some(a) = s.find('[') {
        let Some(b) = s[a..].find("](").map(|b| a + b) else { break };
        let Some(c) = s[b..].find(')').map(|c| b + c) else { break };
        let (label, target) = (&s[a + 1..b], &s[b + 2..c]);
        let href = if let Some(file) = target.strip_suffix(".md").map(|f| format!("{f}.md")) {
            if CHAPTERS.iter().any(|(f, _)| *f == file) { format!("#{}", chapter_id(&file)) } else { target.to_string() }
        } else {
            target.to_string()
        };
        out.push_str(&s[..a]);
        out.push_str(&format!("<a href=\"{href}\">{label}</a>"));
        s = s[c + 1..].to_string();
    }
    out.push_str(&s);
    let mut s = out;
    for (mark, tag) in [("**", "strong"), ("*", "em")] {
        let mut out = String::new();
        let mut open = false;
        let mut rest = s.as_str();
        while let Some(i) = rest.find(mark) {
            // Emphasis needs a word next to it (so a lone * stays).
            let next = rest[i + mark.len()..].chars().next();
            let prev = rest[..i].chars().last();
            let ok = if open { prev.is_some_and(|c| !c.is_whitespace()) } else { next.is_some_and(|c| !c.is_whitespace()) };
            out.push_str(&rest[..i]);
            if ok {
                out.push_str(&if open { format!("</{tag}>") } else { format!("<{tag}>") });
                open = !open;
            } else {
                out.push_str(mark);
            }
            rest = &rest[i + mark.len()..];
        }
        out.push_str(rest);
        if open {
            out.push_str(&format!("</{tag}>"));
        }
        s = out;
    }
    s
}

fn table_row(line: &str, cell: &str) -> String {
    let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
    format!("<tr>{}</tr>\n", cells.iter().map(|c| format!("<{cell}>{}</{cell}>", inline(c.trim()))).collect::<String>())
}

/// One document as HTML; headings get ids under the chapter's.
pub fn to_html(md: &str, chapter: &str, toc: &mut Vec<(u8, String, String)>) -> String {
    let mut ids: Vec<String> = Vec::new();
    let lines: Vec<&str> = md.lines().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut para: Vec<String> = Vec::new();
    let flush = |para: &mut Vec<String>, out: &mut String| {
        if !para.is_empty() {
            out.push_str(&format!("<p>{}</p>\n", inline(&para.join(" "))));
            para.clear();
        }
    };
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_start();
        if t.starts_with("```") {
            flush(&mut para, &mut out);
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code.push(lines[i]);
                i += 1;
            }
            out.push_str(&format!("<pre><code>{}</code></pre>\n", esc(&code.join("\n"))));
            i += 1;
            continue;
        }
        // ![caption](picture.png) on a line of its own: a figure, the
        // picture inside the page (the manual stays one file).
        if let Some(img) = t.trim_end().strip_prefix("![").and_then(|r| r.strip_suffix(')')).and_then(|r| r.split_once("](")) {
            flush(&mut para, &mut out);
            let (caption, file) = img;
            let src = DOCS.with(|d| d.borrow().as_ref().and_then(|d| fs::read(d.join(file)).ok())).map(|b| format!("data:image/png;base64,{}", base64(&b))).unwrap_or_else(|| file.to_string());
            out.push_str(&format!("<figure><img src=\"{src}\" alt=\"{}\" loading=\"lazy\"><figcaption>{}</figcaption></figure>\n", esc(caption), inline(caption)));
            i += 1;
            continue;
        }
        if let Some(level) = (1..=4).find(|n| t.starts_with(&format!("{} ", "#".repeat(*n)))) {
            flush(&mut para, &mut out);
            let text = t[level + 1..].trim();
            let mut id = if level == 1 { chapter.to_string() } else { format!("{chapter}-{}", slug(text)) };
            // Headings with the same words need ids of their own.
            let same = ids.iter().filter(|i| **i == id).count();
            ids.push(id.clone());
            if same > 0 {
                id = format!("{id}-{}", same + 1);
            }
            if level <= 2 {
                toc.push((level as u8, id.clone(), text.to_string()));
            }
            out.push_str(&format!("<h{l} id=\"{id}\">{}</h{l}>\n", inline(text), l = level + 1));
            i += 1;
            continue;
        }
        if t.starts_with('|') {
            flush(&mut para, &mut out);
            out.push_str("<div class=\"table\"><table>\n");
            out.push_str(&table_row(t, "th"));
            i += 1;
            if i < lines.len() && lines[i].trim_start().starts_with("|-") || i < lines.len() && lines[i].trim_start().starts_with("|:") || i < lines.len() && lines[i].replace([' ', '|', '-', ':'], "").is_empty() && lines[i].contains("---") {
                i += 1;
            }
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                out.push_str(&table_row(lines[i], "td"));
                i += 1;
            }
            out.push_str("</table></div>\n");
            continue;
        }
        let bullet = |l: &str| l.trim_start().strip_prefix("- ").or_else(|| l.trim_start().strip_prefix("* ")).map(str::to_string).or_else(|| {
            let tl = l.trim_start();
            let d = tl.find(". ")?;
            tl[..d].chars().all(|c| c.is_ascii_digit()).then(|| tl[d + 2..].to_string())
        });
        if let Some(first) = bullet(line).filter(|_| line.len() - t.len() < 2) {
            flush(&mut para, &mut out);
            let ordered = t.chars().next().is_some_and(|c| c.is_ascii_digit());
            out.push_str(if ordered { "<ol>\n" } else { "<ul>\n" });
            let mut item = vec![first];
            i += 1;
            loop {
                if i >= lines.len() || lines[i].trim().is_empty() {
                    out.push_str(&format!("<li>{}</li>\n", inline(&item.join(" "))));
                    if i + 1 < lines.len() && i < lines.len() && lines[i].trim().is_empty() && bullet(lines[i + 1]).is_some() && lines[i + 1].len() - lines[i + 1].trim_start().len() < 2 {
                        i += 1;
                        item = vec![bullet(lines[i]).unwrap()];
                        i += 1;
                        continue;
                    }
                    break;
                }
                let l = lines[i];
                if let Some(next) = bullet(l).filter(|_| l.len() - l.trim_start().len() < 2) {
                    out.push_str(&format!("<li>{}</li>\n", inline(&item.join(" "))));
                    item = vec![next];
                } else {
                    item.push(l.trim().to_string());
                }
                i += 1;
            }
            out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
            continue;
        }
        if t.is_empty() {
            flush(&mut para, &mut out);
        } else {
            para.push(t.to_string());
        }
        i += 1;
    }
    flush(&mut para, &mut out);
    out
}

const STYLE: &str = r#"
:root { --bg: #fbfbfb; --fg: #1b1b1b; --muted: #5f5f5f; --line: #e3e3e3; --side: #f3f3f3; --accent: #c24e0a; --code: #f0f0f0; }
@media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) { --bg: #1f1f1f; --fg: #ececec; --muted: #a8a8a8; --line: #3a3a3a; --side: #262626; --accent: #ff8a3d; --code: #2c2c2c; } }
:root[data-theme="dark"] { --bg: #1f1f1f; --fg: #ececec; --muted: #a8a8a8; --line: #3a3a3a; --side: #262626; --accent: #ff8a3d; --code: #2c2c2c; }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 15px/1.55 "Segoe UI", system-ui, sans-serif; }
nav { position: fixed; top: 0; left: 0; bottom: 0; width: 290px; overflow-y: auto; background: var(--side); border-right: 1px solid var(--line); padding: 20px 16px; }
nav h1 { font-size: 20px; margin: 0 0 4px; }
nav p { color: var(--muted); margin: 0 0 16px; font-size: 13px; }
nav a { display: block; color: var(--fg); text-decoration: none; padding: 3px 8px; border-radius: 4px; }
nav a.sub { padding-left: 22px; color: var(--muted); font-size: 13px; }
nav a:hover { background: var(--line); }
main { margin-left: 290px; padding: 24px 40px 80px; max-width: 1000px; }
section { border-bottom: 1px solid var(--line); padding-bottom: 24px; margin-bottom: 24px; }
h2 { font-size: 28px; margin-top: 8px; }
h3 { font-size: 21px; margin-top: 28px; }
h4 { font-size: 17px; }
a { color: var(--accent); }
code { background: var(--code); padding: 1px 5px; border-radius: 4px; font: 13px Consolas, "Cascadia Mono", monospace; }
pre { background: var(--code); padding: 12px 14px; border-radius: 6px; overflow-x: auto; }
pre code { padding: 0; background: none; }
.table { overflow-x: auto; }
table { border-collapse: collapse; margin: 12px 0; }
th, td { border: 1px solid var(--line); padding: 6px 10px; text-align: left; vertical-align: top; }
th { background: var(--side); }
figure { margin: 16px 0; }
figure img { max-width: 100%; height: auto; border: 1px solid var(--line); border-radius: 6px; display: block; }
figcaption { font-size: 0.9em; opacity: 0.8; margin-top: 6px; }
@media (max-width: 800px) { nav { position: static; width: auto; border-right: 0; border-bottom: 1px solid var(--line); } main { margin-left: 0; padding: 16px; } }
"#;

thread_local! {
    /// The docs folder, where figures' pictures are read from.
    static DOCS: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out.push(if k <= c.len() { T[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// `tbuild manual`: writes docs/index.html from the chapters.
pub fn manual(paths: &Paths) -> R<()> {
    let docs = paths.repo.join("docs/manual");
    DOCS.with(|d| *d.borrow_mut() = Some(docs.clone()));
    let mut toc: Vec<(u8, String, String)> = Vec::new();
    let mut body = String::new();
    for (file, title) in CHAPTERS {
        let path = if *file == "licences.md" { paths.repo.join("docs").join(file) } else { docs.join(file) };
        let md = fs::read_to_string(&path).ctx(|| format!("reading {}", path.display()))?;
        let id = chapter_id(file);
        let mut t = Vec::new();
        let html = to_html(&md, &id, &mut t);
        // The contents use the chapter's short title.
        if let Some(first) = t.first_mut() {
            first.2 = title.to_string();
        }
        toc.extend(t);
        body.push_str(&format!("<section>\n{html}</section>\n"));
    }
    let nav: String = toc.iter().map(|(l, id, text)| format!("<a href=\"#{id}\"{}>{}</a>\n", if *l == 2 { " class=\"sub\"" } else { "" }, esc(text))).collect();
    let page = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Transom manual</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<nav>\n<h1>Transom</h1>\n<p>The manual. Each chapter ends with its limits.</p>\n{nav}</nav>\n<main>\n{body}</main>\n</body>\n</html>\n"
    );
    // The repository is read-only in the build container: write to /work/out.
    let out = paths.work.join("out").join("index.html");
    fs::write(&out, page).ctx(|| format!("writing {}", out.display()))?;
    println!("tbuild: manual {} ({} chapters, {} headings)", out.display(), CHAPTERS.len(), toc.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown() {
        let mut toc = Vec::new();
        let h = to_html("# Title\n\nSome **bold** and `a<b>` with [link](servers.md).\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n- one\n  two\n- three\n\n```\nx < y\n```\n", "ch-x", &mut toc);
        assert!(h.contains("<h2 id=\"ch-x\">Title</h2>"));
        assert!(h.contains("<strong>bold</strong>"));
        assert!(h.contains("<code>a&lt;b&gt;</code>"));
        assert!(h.contains("<a href=\"#ch-servers\">link</a>"));
        assert!(h.contains("<th>A</th>") && h.contains("<td>2</td>"));
        assert!(h.contains("<li>one two</li>") && h.contains("<li>three</li>"));
        assert!(h.contains("<pre><code>x &lt; y</code></pre>"));
        assert_eq!(toc[0].1, "ch-x");
    }

    /// Two headings with the same words get ids of their own.
    #[test]
    fn same_headings() {
        let mut toc = Vec::new();
        let h = to_html("# A\n\n## Limits\n\n## Limits\n", "ch-x", &mut toc);
        assert!(h.contains("id=\"ch-x-limits\"") && h.contains("id=\"ch-x-limits-2\""));
        assert_eq!(toc[2].1, "ch-x-limits-2");
    }

    /// Every chapter's file is there, and links between chapters lead to one.
    #[test]
    fn chapters_and_links() {
        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        for (file, _) in CHAPTERS {
            let path = if *file == "licences.md" { docs.join(file) } else { docs.join("manual").join(file) };
            let md = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            for part in md.split("](").skip(1) {
                let target = part.split(')').next().unwrap();
                if target.ends_with(".md") {
                    assert!(CHAPTERS.iter().any(|(f, _)| *f == target), "{file}: no chapter {target}");
                }
            }
        }
    }

    #[test]
    fn figures() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let h = to_html("Text
![The *boot* menu](missing.png)
More
", "ch-x", &mut Vec::new());
        assert!(h.contains("<p>Text</p>") && h.contains("<p>More</p>"));
        assert!(h.contains("<figure><img src=\"missing.png\" alt=\"The *boot* menu\""));
        assert!(h.contains("<figcaption>The <em>boot</em> menu</figcaption>"));
    }
}
