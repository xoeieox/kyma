//! Lane B prep: every interactive element on Kyma's own screens carries an
//! accessible name the computer-use lane can target (`aria-label`, or
//! `aria-labelledby`). Kyma's screens are `src/routes/(kyma)/` and
//! `src/lib/kyma/`; the older Worlds half (`/worlds`, `/playground`, `/vtt`)
//! keeps its own layout and isn't held to this.
//!
//! Interactive: `button`, `input` (not hidden), `select`, `textarea`,
//! `summary`, an `a` with an `href`, and any element with `onclick`, a
//! widget `role` or `contenteditable`. A `form`, a `svelte:` element and an
//! element marked `role="presentation"` (a backdrop that closes a dialog)
//! are not controls. A label inside `{#each}` must name its row (hold a
//! `{…}`), so no two rows of a list share one.

use std::path::{Path, PathBuf};

const SCOPE: [&str; 2] = ["src/routes/(kyma)", "src/lib/kyma"];
const CONTROLS: [&str; 5] = ["button", "input", "select", "textarea", "summary"];
const ROLES: [&str; 12] = ["button", "link", "tab", "menuitem", "menuitemradio", "menuitemcheckbox", "option", "checkbox", "radio", "switch", "slider", "textbox"];

fn svelte_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            svelte_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "svelte") {
            out.push(p);
        }
    }
}

/// The markup: `<script>`, `<style>` and comments blanked, newlines kept.
fn markup(src: &str) -> String {
    let mut out = src.to_string();
    for (open, close) in [("<script", "</script>"), ("<style", "</style>"), ("<!--", "-->")] {
        let mut from = 0;
        while let Some(i) = out[from..].find(open).map(|i| i + from) {
            let end = out[i..].find(close).map_or(out.len(), |e| i + e + close.len());
            let blank: String = out[i..end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
            out.replace_range(i..end, &blank);
            from = i + blank.len();
        }
    }
    out
}

/// One opening tag: its name, its text, its line, and how many `{#each}` hold it.
struct Tag {
    name: String,
    text: String,
    line: usize,
    each: usize,
}

/// The tag starting at `i` (a `<` then a letter): where it ends, braces and quotes skipped.
fn tag_end(b: &[u8], i: usize) -> usize {
    let (mut j, mut depth, mut quote) = (i + 1, 0usize, None::<u8>);
    while j < b.len() {
        let c = b[j];
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if depth > 0 => match c {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b'"' | b'\'' | b'`' => {
                    // A string inside an expression: skip to its end.
                    j += 1;
                    while j < b.len() && b[j] != c {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                }
                _ => {}
            },
            None => match c {
                b'"' | b'\'' => quote = Some(c),
                b'{' => depth += 1,
                b'>' => return j,
                _ => {}
            },
        }
        j += 1;
    }
    b.len() - 1
}

fn tags(m: &str) -> Vec<Tag> {
    let b = m.as_bytes();
    let (mut out, mut i, mut each) = (Vec::new(), 0, 0usize);
    while i < b.len() {
        if b[i..].starts_with(b"{#each") {
            each += 1;
        } else if b[i..].starts_with(b"{/each") {
            each = each.saturating_sub(1);
        }
        if b[i] == b'<' && b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            let name_end = m[i + 1..].find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c))).map_or(m.len(), |e| i + 1 + e);
            let end = tag_end(b, i);
            out.push(Tag { name: m[i + 1..name_end].to_string(), text: m[i..=end].to_string(), line: m[..i].matches('\n').count() + 1, each });
            i = end + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn has_attr(tag: &str, attr: &str) -> bool {
    tag.match_indices(attr).any(|(i, _)| tag[..i].ends_with(char::is_whitespace))
}

fn interactive(t: &Tag) -> bool {
    let s = t.text.as_str();
    if t.name == "form" || t.name.starts_with("svelte:") || s.contains("role=\"presentation\"") || s.contains("role=\"none\"") {
        return false;
    }
    if CONTROLS.contains(&t.name.as_str()) {
        return !(t.name == "input" && s.contains("type=\"hidden\""));
    }
    if !t.name.starts_with(|c: char| c.is_ascii_lowercase()) {
        return false; // a component: its own markup is checked
    }
    has_attr(s, "onclick=") || has_attr(s, "contenteditable") || ROLES.iter().any(|r| s.contains(&format!("role=\"{r}\""))) || (t.name == "a" && has_attr(s, "href="))
}

/// The tag's `aria-label` as written (`{expr}` for an expression), or a
/// marker for `aria-labelledby`.
fn label(tag: &str) -> Option<String> {
    if let Some(i) = tag.find("aria-label=") {
        let rest = &tag[i + "aria-label=".len()..];
        return Some(match rest.chars().next() {
            Some('"') => rest[1..].split('"').next().unwrap_or("").to_string(),
            _ => rest.split_whitespace().next().unwrap_or("").to_string(),
        });
    }
    has_attr(tag, "aria-labelledby=").then(|| "{labelledby}".to_string())
}

/// Every problem in one file's source: `line: what`.
fn problems(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in tags(&markup(src)).iter().filter(|t| interactive(t)) {
        let head: String = t.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect();
        match label(&t.text) {
            None => out.push(format!("{}: no aria-label: {head}", t.line)),
            Some(l) if l.trim().is_empty() => out.push(format!("{}: an empty aria-label: {head}", t.line)),
            Some(l) if t.each > 0 && !l.contains('{') => out.push(format!("{}: \"{l}\" is the same on every row of its list: {head}", t.line)),
            _ => {}
        }
    }
    out
}

#[test]
fn every_control_on_kymas_screens_has_a_label() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for d in SCOPE {
        svelte_files(&root.join(d), &mut files);
    }
    files.sort();
    assert!(files.len() > 40, "Kyma's screens: {} files", files.len());
    let mut found = Vec::new();
    let mut controls = 0;
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        controls += tags(&markup(&src)).iter().filter(|t| interactive(t)).count();
        found.extend(problems(&src).into_iter().map(|p| format!("{}:{p}", f.strip_prefix(root).unwrap().display())));
    }
    assert!(controls > 500, "{controls} controls found: is the scan reading the markup?");
    assert!(found.is_empty(), "{} controls need a label the computer-use lane can target:\n{}", found.len(), found.join("\n"));
}

#[test]
fn the_scan_reads_what_counts() {
    let src = r#"<script>let x = '<button>';</script>
<!-- <button>no</button> -->
<button onclick={() => go('a > b')}>Go</button>
<button aria-label="Save">Save</button>
<div class="scrim" role="presentation" onclick={close}></div>
<form onsubmit={send} onclick={(e) => e.stopPropagation()}></form>
<input type="hidden" value="1" />
<Seg label="Text size" />
<a href="/play" aria-label={label}>Play</a>
{#each rows as r (r.id)}
  <button aria-label="Remove">x</button>
  <button aria-label="Remove {r.name}">x</button>
  <span role="button" tabindex="0" aria-labelledby="h-{r.id}">{r.name}</span>
{/each}
<select
  aria-label=""
></select>
<a class="x">not a link</a>"#;
    let p = problems(src);
    assert_eq!(p.len(), 3, "{p:#?}");
    assert!(p[0].starts_with("3: no aria-label: <button onclick"), "{}", p[0]);
    assert!(p[1].starts_with("11: \"Remove\" is the same on every row"), "{}", p[1]);
    assert!(p[2].starts_with("15: an empty aria-label"), "{}", p[2]);
}
