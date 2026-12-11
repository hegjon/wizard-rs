//! i18n.sh and setup-form.sh's text lookups, ported.
//!
//! Two catalog families, as in bash:
//! - ISO strings (`t`): `$OMARCHY_ISO_I18N_DIR/en.json` with `<code>.json` laid over it.
//! - setup-form strings (`form_text`): `$OMARCHY_PATH/default/i18n/<lang>/cli.json`, then the en
//!   one; the first catalog that has the key wins.
use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

pub const CONSOLE_LANGUAGES: &[&str] = &[
    "bg", "ca", "cs", "da", "de", "el", "en", "es-MX", "et", "fi", "fil", "fr", "ga", "hr", "hu",
    "id", "is", "it", "lt", "lv", "ms", "nl", "no", "pl", "pt", "pt-BR", "ro", "ru", "sk", "sl",
    "sr", "sv", "sw", "tr", "uk", "uz",
];

/// `^[a-z]{2,3}(-[A-Z]{2})?$`
pub fn code_ok(code: &str) -> bool {
    let (base, region) = match code.split_once('-') {
        Some((b, r)) => (b, Some(r)),
        None => (code, None),
    };
    (2..=3).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()))
}

fn kmscon_on() -> bool {
    std::env::var("OMARCHY_KMSCON").as_deref() == Ok("1")
}

#[derive(Clone)]
pub struct Iso {
    pub dir: String,
    map: HashMap<String, String>,
}

fn flat_strings(path: &str, into: &mut HashMap<String, String>) -> bool {
    let Ok(b) = std::fs::read(path) else { return false };
    let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(&b) else { return false };
    for (k, v) in o {
        if let Value::String(s) = v {
            into.insert(k, s);
        }
    }
    true
}

impl Iso {
    /// i18n_needs_kmscon: CJK scripts the VT font cannot draw.
    pub fn needs_kmscon(dir: &str, code: &str) -> bool {
        (code.starts_with("zh-") || code == "ja" || code == "ko")
            && Path::new(&format!("{dir}/{code}.json")).is_file()
    }

    /// i18n_translated: a catalog exists and the console can draw it.
    pub fn translated(dir: &str, code: &str) -> bool {
        if !code_ok(code) || std::fs::File::open(format!("{dir}/{code}.json")).is_err() {
            return false;
        }
        !(Self::needs_kmscon(dir, code) && !kmscon_on())
    }

    /// i18n_load
    pub fn load(dir: &str, code: &str) -> Iso {
        Self::read(dir, if Self::translated(dir, code) { code } else { "en" })
    }

    /// en.json overlaid with `code`.json, whether or not the console can draw it.
    pub fn read(dir: &str, code: &str) -> Iso {
        let mut map = HashMap::new();
        flat_strings(&format!("{dir}/en.json"), &mut map);
        if code != "en" {
            flat_strings(&format!("{dir}/{code}.json"), &mut map);
        }
        Iso { dir: dir.into(), map }
    }

    pub fn t(&self, key: &str, args: &[&str]) -> String {
        subst(self.map.get(key).map_or(key, |s| s.as_str()), args)
    }
}

/// `%1`, `%2`, … in order, as bash's `${text//%$i/$arg}` loop does.
pub fn subst(s: &str, args: &[&str]) -> String {
    let mut s = s.to_string();
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("%{}", i + 1), a);
    }
    s
}

/// i18n.sh's display_width: one column a char, two for the listed wide ranges.
pub fn display_width(s: &str) -> usize {
    const WIDE: &[(u32, u32)] = &[
        (0x1100, 0x115F),
        (0x2E80, 0x3029),
        (0x3030, 0x303E),
        (0x3040, 0x3098),
        (0x309B, 0xA4CF),
        (0xAC00, 0xD7A3),
        (0xF900, 0xFAFF),
        (0xFE10, 0xFE19),
        (0xFE30, 0xFE4F),
        (0xFF00, 0xFF60),
        (0xFFE0, 0xFFE6),
        (0x1F300, 0x1F64F),
        (0x1F900, 0x1F9FF),
        (0x20000, 0x3FFFD),
    ];
    s.chars()
        .map(|c| {
            let c = c as u32;
            if WIDE.iter().any(|&(a, b)| (a..=b).contains(&c)) { 2 } else { 1 }
        })
        .sum()
}

/// setup-form.sh's form_text catalogs: the form language's cli.json, then en's.
#[derive(Clone)]
pub struct Form {
    cats: Vec<HashMap<String, String>>,
}

/// Flatten nested JSON objects to dotted keys (`setupForm.usernamePrompt`), as jq paths read them.
fn flatten(prefix: &str, v: &Value, into: &mut HashMap<String, String>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                let p = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&p, v, into);
            }
        }
        Value::String(s) => {
            into.insert(prefix.to_string(), s.clone());
        }
        _ => {}
    }
}

impl Form {
    pub fn load(omarchy_i18n: &str, lang: &str) -> Form {
        let mut cats = vec![];
        let mut codes = vec![];
        if code_ok(lang) && lang != "en" {
            codes.push(lang);
        }
        codes.push("en");
        for c in codes {
            let Ok(b) = std::fs::read(format!("{omarchy_i18n}/{c}/cli.json")) else { continue };
            let Ok(v) = serde_json::from_slice::<Value>(&b) else { continue };
            let mut m = HashMap::new();
            flatten("", &v, &mut m);
            cats.push(m);
        }
        Form { cats }
    }

    pub fn t(&self, key: &str, args: &[&str]) -> String {
        let s = self.cats.iter().find_map(|c| c.get(key)).map_or(key, |s| s.as_str());
        subst(s, args)
    }
}

/// One row of omarchy's default/i18n/locales.json.
#[derive(Clone, Debug)]
pub struct Locale {
    pub code: String,
    pub name: String,
    pub english_name: String,
}

pub fn read_locales(path: &str) -> Option<Vec<Locale>> {
    let v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = vec![];
    match &v {
        Value::Object(o) => {
            for (code, e) in o {
                out.push(Locale { code: code.clone(), name: s(e, "name"), english_name: s(e, "englishName") });
            }
        }
        Value::Array(a) => {
            for e in a {
                out.push(Locale { code: s(e, "code"), name: s(e, "name"), english_name: s(e, "englishName") });
            }
        }
        _ => return None,
    }
    Some(out)
}

/// The configurator's language_label: the native name where the installer is translated into
/// it (`translated` = Iso::translated), else the English name; the code for an unknown one.
pub fn language_label(locales: &[Locale], code: &str, translated: bool) -> String {
    let Some(l) = locales.iter().find(|l| l.code == code) else { return code.into() };
    if translated { l.name.clone() } else { l.english_name.clone() }
}

/// language_rows' sort key: a leading Í or Č folded, then jq's ascii_downcase.
pub fn sort_key(label: &str) -> String {
    let s = if let Some(r) = label.strip_prefix('Í') {
        format!("I{r}")
    } else if let Some(r) = label.strip_prefix('Č') {
        format!("C{r}")
    } else {
        label.to_string()
    };
    s.to_ascii_lowercase()
}

/// language_rows: (label, code), the current language first, then by sort_key.
pub fn language_rows(locales: &[Locale], iso_dir: &str, current: &str) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = locales
        .iter()
        .map(|l| (language_label(locales, &l.code, Iso::translated(iso_dir, &l.code)), l.code.clone()))
        .collect();
    rows.sort_by_cached_key(|(label, code)| (code != current, sort_key(label)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        for ok in ["en", "fil", "pt-BR", "zh-TW"] {
            assert!(code_ok(ok), "{ok}");
        }
        for bad in ["", "e", "engl", "EN", "pt-br", "pt-BRA", "pt_BR", "../x"] {
            assert!(!code_ok(bad), "{bad}");
        }
    }

    #[test]
    fn widths() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("日本語"), 6);
        assert_eq!(display_width("한국"), 4);
        assert_eq!(display_width("Ærø"), 3);
    }

    #[test]
    fn substitution() {
        assert_eq!(subst("%1 on %2, %1", &["a", "b"]), "a on b, a");
        assert_eq!(subst("plain", &[]), "plain");
    }
}
