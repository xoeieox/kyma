//! The split's boundary test (split r1 §4, D-167, D-168, D-175). Where a file
//! lives says its tier; every `crate::` path it uses must point to a tier it
//! may reach:
//!
//! - the engine reaches only the engine;
//! - a mod reaches the engine, itself and the mods it declares in `NEEDS`;
//! - a plugin (`plugins/`) reaches itself and, of the engine, only `seam` (and
//!   `agent`/`digest` for their types): it never names `library` or `chat`, so what
//!   it reads is handed to it and what it hands back goes through the seam;
//! - the app and the host adapter (`commands/`, `lib.rs`) reach anything.
//!
//! Leaks that existed when the split began are listed in `KNOWN`. A new leak
//! fails the test, and so does a listed one that is gone, so the list only
//! ever shrinks.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tier {
    Engine,
    Mod(&'static str),
    App,
    Plugin,
    Host,
}

/// Which mods each mod may use. The body mod's fight link needs combat;
/// combat and the body mod's contests roll the dice mod's d20.
const NEEDS: &[(&str, &[&str])] = &[("body", &["combat", "dice"]), ("combat", &["dice"]), ("dice", &[]), ("psychology", &[]), ("trackers", &[]), ("powers", &["trackers", "dice", "body"])];

/// Leaks that were there when the split began: `file -> module`.
const KNOWN: &[&str] = &[
    // engine -> mods: the card view shows its reading; character prompts name primitives (the Worlds half).
    "engine/library.rs -> readings",
    "engine/llm/prompts.rs -> primitives",
    // engine -> app: consent reads Create's fields, the card view its portrait, the session view the test notes.
    "engine/chat.rs -> guide_tests",
    "engine/consent.rs -> create",
    "engine/library.rs -> create",
    // engine -> the Worlds half: the model prompts still carry its CPU context (out of scope, split r1 §6).
    "engine/llm/parse.rs -> cpu",
    "engine/llm/parse.rs -> models",
    "engine/llm/prompts.rs -> cpu",
    "engine/llm/prompts.rs -> game_systems",
    "engine/llm/prompts.rs -> models",
    // mods -> app
    "mods/body/mod.rs -> assistant",
    "mods/psychology/reading_queue.rs -> create",
];

fn tier_of_file(rel: &str) -> Tier {
    if rel.starts_with("engine/") {
        Tier::Engine
    } else if rel.starts_with("mods/body/") {
        Tier::Mod("body")
    } else if rel.starts_with("mods/combat/") {
        Tier::Mod("combat")
    } else if rel.starts_with("mods/dice/") {
        Tier::Mod("dice")
    } else if rel.starts_with("mods/psychology/") {
        Tier::Mod("psychology")
    } else if rel.starts_with("mods/trackers/") {
        Tier::Mod("trackers")
    } else if rel.starts_with("mods/powers/") {
        Tier::Mod("powers")
    } else if rel.starts_with("plugins/") {
        Tier::Plugin
    } else if rel.starts_with("app/") {
        Tier::App
    } else {
        Tier::Host
    }
}

/// The tier of a module reached as `crate::<name>`.
fn tier_of_module(name: &str) -> Option<Tier> {
    Some(match name {
        "engine" | "agent" | "digest" | "seam" | "branch" | "bundles" | "registry" | "canon" | "chance" | "chat" | "checks" | "fields" | "settings" | "claims" | "gate" | "play" | "compaction" | "consent" | "constants" | "kinds" | "library" | "lineage" | "lore" | "llm" | "packs" | "replies"
        | "rounds" | "rules" | "scenes" | "schema" | "staging" | "things" | "turn" | "vault" | "world" => Tier::Engine,
        "body" => Tier::Mod("body"),
        "combat" | "encounter" => Tier::Mod("combat"),
        "dice" => Tier::Mod("dice"),
        "trackers" => Tier::Mod("trackers"),
        "powers" => Tier::Mod("powers"),
        "archetypes" | "decompose" | "primitives" | "reading_queue" | "readings" => Tier::Mod("psychology"),
        "mods" => return None, // only `mods::x` paths, read by their next segment
        "plugins" | "render" => Tier::Plugin,
        "commands" | "schemas" => Tier::Host,
        _ => Tier::App,
    })
}

fn allowed(from: Tier, to: Tier) -> bool {
    match (from, to) {
        (Tier::App | Tier::Host, _) => true,
        (Tier::Engine, Tier::Engine) => true,
        (Tier::Engine, _) => false,
        (Tier::Mod(_), Tier::Engine) => true,
        (Tier::Mod(a), Tier::Mod(b)) => a == b || NEEDS.iter().any(|(m, n)| *m == a && n.contains(&b)),
        (Tier::Mod(_), _) => false,
        (Tier::Plugin, Tier::Plugin) => true,
        (Tier::Plugin, _) => false,
    }
}

/// What of the engine a plugin may name: the seam, and the types its documents are made of.
fn plugin_may_name(m: &str) -> bool {
    matches!(m, "seam" | "agent" | "digest")
}

fn ident(s: &str) -> &str {
    let end = s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(s.len());
    &s[..end]
}

/// Every module named right after `crate::` in `code`, braces included.
fn modules_used(code: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in code.lines() {
        let line = line.trim_start();
        if line.starts_with("//") {
            continue;
        }
        let mut rest = line;
        while let Some(i) = rest.find("crate::") {
            rest = &rest[i + "crate::".len()..];
            let mut names: Vec<&str> = Vec::new();
            if let Some(inner) = rest.strip_prefix('{') {
                let close = inner.find('}').unwrap_or(inner.len());
                names.extend(inner[..close].split(',').map(|p| ident(p.trim())));
            } else {
                names.push(ident(rest));
            }
            for n in names {
                // `crate::mods::body::..` reads as `body`.
                let n = if n == "mods" { ident(rest.trim_start_matches("mods::")) } else { n };
                if !n.is_empty() {
                    out.insert(n.to_string());
                }
            }
        }
    }
    out
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The shipped part of a file: `#[cfg(test)]` modules are cut (split S8). A
/// test may open the whole app's library (`schemas::migrate`), so the tiers
/// are held on the code that ships, not on its tests.
fn shipped(code: &str) -> String {
    let mut out = String::new();
    let mut lines = code.lines().peekable();
    while let Some(l) = lines.next() {
        if l.trim() == "#[cfg(test)]" {
            if let Some(next) = lines.peek() {
                let n = next.trim_start();
                if (n.starts_with("mod ") || n.starts_with("pub mod ") || n.starts_with("pub(crate) mod ")) && n.ends_with('{') {
                    // A module-level test block ends at the first `}` in column 0.
                    for l in lines.by_ref() {
                        if l == "}" {
                            break;
                        }
                    }
                    continue;
                }
            }
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// Files that are test modules of their own (`#[cfg(test)] mod x;`).
fn test_files(files: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for f in files {
        let code = std::fs::read_to_string(f).unwrap();
        let dir = if f.file_name().is_some_and(|n| n == "mod.rs" || n == "lib.rs") { f.parent().unwrap().to_path_buf() } else { f.with_extension("") };
        let mut prev_test = false;
        for l in code.lines() {
            let t = l.trim();
            if prev_test {
                if let Some(name) = t.strip_prefix("mod ").and_then(|r| r.strip_suffix(';')) {
                    out.insert(dir.join(format!("{name}.rs")));
                    out.insert(dir.join(name).join("mod.rs"));
                }
            }
            prev_test = t == "#[cfg(test)]";
        }
    }
    out
}

fn leaks() -> BTreeSet<String> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let tests = test_files(&files);
    let mut found = BTreeSet::new();
    for f in files {
        if tests.contains(&f) {
            continue;
        }
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let from = tier_of_file(&rel);
        for m in modules_used(&shipped(&std::fs::read_to_string(&f).unwrap())) {
            if let Some(to) = tier_of_module(&m) {
                if !allowed(from, to) && !(from == Tier::Plugin && plugin_may_name(&m)) {
                    found.insert(format!("{rel} -> {m}"));
                }
            }
        }
    }
    found
}

#[test]
fn tiers_reach_only_what_they_may() {
    let found = leaks();
    let known: BTreeSet<String> = KNOWN.iter().map(|s| s.to_string()).collect();
    let new: Vec<_> = found.difference(&known).collect();
    let gone: Vec<_> = known.difference(&found).collect();
    assert!(new.is_empty(), "new leaks across the split (fix them, don't list them): {new:#?}");
    assert!(gone.is_empty(), "these leaks are fixed; take them off KNOWN: {gone:#?}");
}

#[test]
fn the_scanner_reads_paths_and_braces() {
    let used = modules_used("use crate::{chat, body::claims};\n// crate::journal\nlet x = crate::mods::encounter::fold(&e);");
    assert_eq!(used.into_iter().collect::<Vec<_>>(), vec!["body", "chat", "encounter"]);
    assert!(allowed(Tier::Mod("body"), Tier::Mod("combat")));
    assert!(!allowed(Tier::Mod("combat"), Tier::Mod("body")));
    assert!(!allowed(Tier::Engine, Tier::App));
    let cut = shipped("use crate::chat;\n#[cfg(test)]\nmod tests {\n    use crate::journal;\n    fn f() {\n    }\n}\nuse crate::canon;\n");
    assert_eq!(modules_used(&cut).into_iter().collect::<Vec<_>>(), vec!["canon", "chat"]);
}

#[test]
fn the_plugin_tier_reaches_the_seam_and_not_the_library() {
    assert!(allowed(Tier::Plugin, Tier::Plugin));
    assert!(!allowed(Tier::Plugin, Tier::Engine) && plugin_may_name("seam") && !plugin_may_name("library") && !plugin_may_name("chat"));
    assert_eq!(tier_of_file("plugins/render/mod.rs"), Tier::Plugin);
    assert_eq!(tier_of_module("plugins"), Some(Tier::Plugin));
    // T14: a plugin file that names the library or the chat is a leak.
    let used = modules_used("use crate::library::x;\nuse crate::chat;\nuse crate::seam;");
    let leaks: Vec<_> = used.iter().filter(|m| tier_of_module(m).is_some_and(|to| !allowed(Tier::Plugin, to) && !plugin_may_name(m))).cloned().collect();
    assert_eq!(leaks, vec!["chat".to_string(), "library".to_string()]);
}

#[test]
fn each_loaded_mod_declares_what_the_boundary_allows() {
    for m in crate::mods::ALL {
        let listed = NEEDS.iter().find(|(id, _)| *id == m.id()).map(|(_, n)| *n);
        assert_eq!(listed, Some(m.needs()), "{}: its needs() and NEEDS here must agree", m.id());
    }
}

#[test]
fn each_mod_on_combats_extension_points_needs_combat() {
    for l in crate::mods::FIGHT {
        let m = crate::mods::ALL.iter().find(|m| m.id() == l.id()).unwrap_or_else(|| panic!("{} links into fights but isn't loaded", l.id()));
        assert!(m.needs().contains(&"combat"), "{} links into fights, so it needs combat", l.id());
    }
}
