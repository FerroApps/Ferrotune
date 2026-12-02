//! UI translations: English (the source language, the strings in the code)
//! and Spanish (the catalog in [`es`]).
//!
//! Adding a string: write the English literal inside `tr("…")` (or
//! `trf(tr("… {name} …"), &[("name", &value)])` for values), then add the
//! same literal as the key of an entry in `es.rs`. The source-scan test
//! below fails until every `tr("…")` literal under `src/` has a translation.
//! Whole sentences go in one string with placeholders; plurals are separate
//! strings chosen in code.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

mod es;

/// The language the UI is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

/// The user's choice in Settings. `System` follows the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LangPref {
    #[default]
    System,
    En,
    Es,
}

impl LangPref {
    /// The language this choice draws in on this machine.
    pub fn resolve(self) -> Lang {
        match self {
            Self::System => system_lang(),
            Self::En => Lang::En,
            Self::Es => Lang::Es,
        }
    }
}

/// Current language, as a `Lang` discriminant. Starts in English so tests
/// are deterministic; the app sets it from the settings before the first
/// view.
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Make `lang` the language of every following [`tr`] / [`trf`] call.
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// The language currently in use.
pub fn lang() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::Es,
        _ => Lang::En,
    }
}

/// The language the environment asks for: `FERRO_LANG` (for screenshots and
/// tests), then the first non-empty of `LC_ALL`, `LC_MESSAGES`, `LANG`.
/// Windows has no locale lookup here (no Windows crate is a dependency), so
/// it falls back to the environment and then English.
pub fn system_lang() -> Lang {
    if let Some(v) = non_empty_env("FERRO_LANG") {
        return from_locale(&v);
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| non_empty_env(k))
        .map_or(Lang::En, |v| from_locale(&v))
}

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn from_locale(s: &str) -> Lang {
    if s.trim().starts_with("es") {
        Lang::Es
    } else {
        Lang::En
    }
}

fn es_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| es::ES.iter().copied().collect())
}

/// Translate a source string. English returns it unchanged; a string with no
/// translation is returned as it is.
pub fn tr(s: &'static str) -> &'static str {
    translate(lang(), s)
}

fn translate(lang: Lang, s: &'static str) -> &'static str {
    match lang {
        Lang::En => s,
        Lang::Es => es_map().get(s).copied().unwrap_or(s),
    }
}

/// Fill the `{name}` placeholders of a (translated) template. Unknown
/// placeholders are kept as written.
pub fn trf(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            rest = &rest[start..];
            break;
        };
        let name = &after[..end];
        match args.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => out.push_str(&v.to_string()),
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The `{name}` placeholders of a template, sorted (checked by the tests).
#[cfg(test)]
fn placeholders(s: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        let name = &after[..end];
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            names.push(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn catalog_keys_are_unique_and_values_filled() {
        let mut seen = HashSet::new();
        for (k, v) in es::ES {
            assert!(seen.insert(*k), "duplicate key: {k}");
            assert!(!k.is_empty(), "empty key");
            assert!(!v.trim().is_empty(), "empty translation for {k:?}");
        }
    }

    #[test]
    fn placeholders_match_between_source_and_translation() {
        for (k, v) in es::ES {
            assert_eq!(
                placeholders(k),
                placeholders(v),
                "placeholders differ for {k:?}"
            );
        }
    }

    #[test]
    fn trf_fills_named_placeholders() {
        let n = 3;
        let s = trf(
            "{count} songs by {artist}",
            &[("count", &n), ("artist", &"X")],
        );
        assert_eq!(s, "3 songs by X");
        assert_eq!(trf("{missing} {", &[]), "{missing} {");
    }

    #[test]
    fn translate_is_identity_in_english_and_falls_back() {
        assert_eq!(translate(Lang::En, "Settings"), "Settings");
        assert_eq!(translate(Lang::Es, "Settings"), "Ajustes");
        assert_eq!(
            translate(Lang::Es, "Not in the catalog"),
            "Not in the catalog"
        );
    }

    #[test]
    fn locale_parsing() {
        assert_eq!(from_locale("es_ES.UTF-8"), Lang::Es);
        assert_eq!(from_locale("es"), Lang::Es);
        assert_eq!(from_locale("en_US.UTF-8"), Lang::En);
        assert_eq!(from_locale("C"), Lang::En);
        assert_eq!(LangPref::En.resolve(), Lang::En);
        assert_eq!(LangPref::Es.resolve(), Lang::Es);
    }

    /// The shortcuts dialog translates its table at display time (it is a
    /// `const`), so its strings are checked here instead of by the scan.
    #[test]
    fn shortcut_help_is_translated() {
        let keys: HashSet<&str> = es::ES.iter().map(|(k, _)| *k).collect();
        for (section, rows) in crate::app::shortcuts::HELP {
            assert!(
                keys.contains(section),
                "missing shortcut section {section:?}"
            );
            for (_, what) in *rows {
                assert!(keys.contains(what), "missing shortcut label {what:?}");
            }
        }
    }

    /// Every `tr("…")` literal in `src/` must have a Spanish entry, so a new
    /// English string cannot ship untranslated.
    #[test]
    fn every_tr_literal_is_in_the_catalog() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let src_i18n = src.join("i18n");
        let keys: HashSet<&str> = es::ES.iter().map(|(k, _)| *k).collect();
        let mut missing = Vec::new();
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                // The i18n module itself documents the `tr("…")` form.
                if p.extension().and_then(|x| x.to_str()) != Some("rs") || p.starts_with(&src_i18n)
                {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&p) else {
                    continue;
                };
                for lit in tr_literals(&text) {
                    if !keys.contains(lit.as_str()) {
                        missing.push(format!("{}: {lit:?}", p.display()));
                    }
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "untranslated strings:\n{}",
            missing.join("\n")
        );
    }

    /// The literal arguments of every `tr("…")` call in `text`.
    fn tr_literals(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(i) = rest.find("tr(\"") {
            // `tr(` must start an identifier, not e.g. `str(` or `ptr(`.
            let boundary = rest[..i]
                .chars()
                .last()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
            let body = &rest[i + 4..];
            let mut lit = String::new();
            let mut chars = body.chars();
            let mut closed = false;
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            lit.push(if n == 'n' { '\n' } else { n });
                        }
                    }
                    '"' => {
                        closed = true;
                        break;
                    }
                    c => lit.push(c),
                }
            }
            if boundary && closed {
                out.push(lit);
            }
            rest = body;
        }
        out
    }
}
