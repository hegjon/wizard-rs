//! i18n.sh and setup-form.sh's text lookups, ported.
//!
//! Two catalog families, as in bash:
//! - ISO strings (`t`): `$OMARCHY_ISO_I18N_DIR/en.json` with `<code>.json` laid over it.
//! - setup-form strings (`form_text`): `$OMARCHY_PATH/default/i18n/<lang>/cli.json`, then the en
//!   one; the first catalog that has the key wins.
use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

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

/// Whether this console is kmscon, which draws CJK and takes its keymap and font at launch.
pub fn kmscon_on() -> bool {
    std::env::var("OMARCHY_KMSCON").as_deref() == Ok("1")
}

/// A JSON file's value; None when it can't be read or parsed.
pub fn read_json(path: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

#[derive(Clone)]
pub struct Iso {
    pub dir: String,
    map: HashMap<String, String>,
}

/// The top-level strings of a JSON object file.
fn flat_strings(path: &str, into: &mut HashMap<String, String>) {
    let Some(Value::Object(o)) = read_json(path) else {
        return;
    };
    for (k, v) in o {
        if let Value::String(s) = v {
            into.insert(k, s);
        }
    }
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
        Self::read(
            dir,
            if Self::translated(dir, code) {
                code
            } else {
                "en"
            },
        )
    }

    /// en.json overlaid with `code`.json, whether or not the console can draw it.
    pub fn read(dir: &str, code: &str) -> Iso {
        let mut map = HashMap::new();
        flat_strings(&format!("{dir}/en.json"), &mut map);
        if code != "en" {
            flat_strings(&format!("{dir}/{code}.json"), &mut map);
        }
        Iso {
            dir: dir.into(),
            map,
        }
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
                let p = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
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
            let Some(v) = read_json(&format!("{omarchy_i18n}/{c}/cli.json")) else {
                continue;
            };
            let mut m = HashMap::new();
            flatten("", &v, &mut m);
            cats.push(m);
        }
        Form { cats }
    }

    pub fn t(&self, key: &str, args: &[&str]) -> String {
        let s = self
            .cats
            .iter()
            .find_map(|c| c.get(key))
            .map_or(key, |s| s.as_str());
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
    let v = read_json(path)?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = vec![];
    match &v {
        Value::Object(o) => {
            for (code, e) in o {
                out.push(Locale {
                    code: code.clone(),
                    name: s(e, "name"),
                    english_name: s(e, "englishName"),
                });
            }
        }
        Value::Array(a) => {
            for e in a {
                out.push(Locale {
                    code: s(e, "code"),
                    name: s(e, "name"),
                    english_name: s(e, "englishName"),
                });
            }
        }
        _ => return None,
    }
    Some(out)
}

/// The configurator's language_label: the native name where the installer is translated into
/// it (`translated` = Iso::translated), else the English name; the code for an unknown one.
pub fn language_label(locales: &[Locale], code: &str, translated: bool) -> String {
    let Some(l) = locales.iter().find(|l| l.code == code) else {
        return code.into();
    };
    if translated {
        l.name.clone()
    } else {
        l.english_name.clone()
    }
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
        .map(|l| {
            (
                language_label(locales, &l.code, Iso::translated(iso_dir, &l.code)),
                l.code.clone(),
            )
        })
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
    fn substitution() {
        assert_eq!(subst("%1 on %2, %1", &["a", "b"]), "a on b, a");
        assert_eq!(subst("plain", &[]), "plain");
    }
}
