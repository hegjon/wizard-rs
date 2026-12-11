//! setup-form.sh's non-UI logic: the keyboard list, username rules, the hostname and the
//! timezone guess. Prompts live in ui.rs.
use std::process::Command;

/// `OMARCHY_KEYBOARD_LAYOUTS`, copied verbatim from setup-form.sh into ref/.
const LAYOUTS_SH: &str = include_str!("../ref/keyboard-layouts.sh");

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub label: String,
    pub keymap: String,
    /// `none` when the row has no input method, as omarchy_prompt_keyboard defaults it.
    pub im: String,
    pub xkb: String,
}

pub fn layouts() -> Vec<Layout> {
    let body = LAYOUTS_SH
        .split_once("OMARCHY_KEYBOARD_LAYOUTS=$'")
        .map_or(LAYOUTS_SH, |(_, b)| b);
    let body = body.rsplit_once('\'').map_or(body, |(b, _)| b);
    body.lines()
        .filter(|l| l.contains('|'))
        .map(|l| {
            let mut f = l.split('|');
            let mut next = || f.next().unwrap_or("").to_string();
            let (label, keymap, im, xkb) = (next(), next(), next(), next());
            Layout {
                label,
                keymap,
                im: if im.is_empty() { "none".into() } else { im },
                xkb,
            }
        })
        .collect()
}

pub const DEFAULT_KEYBOARD: &str = "English (US)";
pub const HOSTNAME_DEFAULT: &str = "omarchy";

const RESERVED: &[&str] = &[
    "root",
    "bin",
    "daemon",
    "mail",
    "ftp",
    "http",
    "nobody",
    "dbus",
    "systemd-coredump",
    "systemd-network",
    "systemd-oom",
    "systemd-journal-remote",
    "systemd-resolve",
    "systemd-timesync",
    "tss",
    "uuidd",
    "alpm",
    "git",
    "avahi",
    "cups",
    "cups-browsed",
    "lp",
    "_talkd",
    "polkitd",
    "rtkit",
    "qemu",
    "brltty",
    "gluster",
    "rpc",
    "libvirt-qemu",
    "pcscd",
    "nvidia-persistenced",
    "sddm",
];

#[derive(Debug, PartialEq)]
pub enum UserErr {
    Invalid,
    Reserved,
}

/// `^[a-z_][a-z0-9_-]*[$]?$` then the reserved list. (omarchy_username_taken is `return 1`.)
pub fn check_username(u: &str) -> Result<(), UserErr> {
    let core = u.strip_suffix('$').unwrap_or(u);
    let b = core.as_bytes();
    let ok = !b.is_empty()
        && (b[0].is_ascii_lowercase() || b[0] == b'_')
        && b[1..]
            .iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-');
    if !ok {
        Err(UserErr::Invalid)
    } else if RESERVED.contains(&u) {
        Err(UserErr::Reserved)
    } else {
        Ok(())
    }
}

/// `^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$`
pub fn hostname_ok(h: &str) -> bool {
    let b = h.as_bytes();
    let an = |c: &u8| c.is_ascii_alphanumeric();
    match b.len() {
        1 => an(&b[0]),
        2..=63 => an(&b[0]) && an(&b[b.len() - 1]) && b.iter().all(|c| an(c) || *c == b'-'),
        _ => false,
    }
}

/// omarchy_hostname_slug: lowercase, runs of non-[a-z0-9] to `-`, trimmed.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out
}

/// bash `${s:0:n}`: the first n characters.
fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn read(p: &str) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim_end_matches('\n').to_string())
}

/// omarchy_hardware_name
pub fn hardware_name(dmi: &str, tree: &str) -> String {
    let (mut vendor, mut model) = (String::new(), String::new());
    if let Some(v) = read(&format!("{dmi}/sys_vendor")) {
        let f = if v.to_lowercase() == "lenovo" {
            "product_version"
        } else {
            "product_name"
        };
        model = read(&format!("{dmi}/{f}")).unwrap_or_default();
        vendor = v;
    } else if let Ok(b) = std::fs::read(tree) {
        let m: String = String::from_utf8_lossy(&b).replace('\0', "");
        vendor = m.split(' ').next().unwrap_or("").to_string();
        model = m[vendor.len()..].to_string();
    }
    let all = format!("{} {}", vendor.to_lowercase(), model.to_lowercase());
    if [
        "qemu",
        "virtualbox",
        "vmware",
        "virtual machine",
        "kvm",
        "parallels",
        "bochs",
    ]
    .iter()
    .any(|k| all.contains(k))
        || all.starts_with("xen ")
    {
        return "vm".into();
    }
    let junk = |s: &str| {
        ["to be filled", "default string", "not applicable"]
            .iter()
            .any(|k| s.contains(k))
    };
    let vl = vendor.to_lowercase();
    if junk(&vl) || vl.contains("system manufacturer") {
        vendor.clear();
    }
    let ml = model.to_lowercase();
    if junk(&ml) || ml.contains("system product name") {
        model.clear();
    }
    let first = slug(vendor.split(' ').next().unwrap_or(""));
    let maker = match first.as_str() {
        "asustek" => "asus".to_string(),
        "micro-star" => "msi".into(),
        "hewlett-packard" => "hp".into(),
        _ => first.clone(),
    };
    // sed 's/([^)]*)//g', slug, then split on '-'.
    let mut unparen = String::new();
    let mut rest = model.as_str();
    while let Some(i) = rest.find('(') {
        let Some(j) = rest[i..].find(')') else { break };
        unparen.push_str(&rest[..i]);
        rest = &rest[i + j + 1..];
    }
    unparen.push_str(rest);
    let s = slug(&unparen);
    let mut words: Vec<&str> = s.split('-').filter(|w| !w.is_empty()).collect();
    if words.first().is_some_and(|w| *w == maker || *w == first) {
        words.remove(0);
    }
    let model = format!(
        "{}{}",
        words.first().unwrap_or(&""),
        words.get(1).unwrap_or(&"")
    );
    format!("{} {}", head(&maker, 12), head(&model, 16))
}

/// omarchy_generate_hostname
pub fn generate_hostname(username: &str, hardware: &str) -> String {
    let hw = if hardware.trim().is_empty() {
        HOSTNAME_DEFAULT
    } else {
        hardware
    };
    let h = slug(&format!("{} {hw}", head(username, 30)));
    if hostname_ok(&h) {
        h
    } else {
        HOSTNAME_DEFAULT.into()
    }
}

/// `timedatectl list-timezones`
pub fn zones() -> Vec<String> {
    Command::new("timedatectl")
        .arg("list-timezones")
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// omarchy_prompt_timezone's guess: preset, then geo.omarchy.org, then the fallback.
pub fn guess_timezone(preset: Option<&str>, fallback: Option<&str>) -> Option<String> {
    if let Some(p) = preset.filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    let geo = Command::new("curl")
        .args(["-fsS", "--max-time", "5", "https://geo.omarchy.org/"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|v| {
            v.get("timezone")
                .and_then(|t| t.as_str())
                .map(str::to_string)
        })
        .filter(|t| !t.is_empty());
    geo.or_else(|| fallback.filter(|f| !f.is_empty()).map(str::to_string))
}

/// The guess moves to the top when it is a real zone.
pub fn order_zones(mut zones: Vec<String>, guess: Option<&str>) -> Vec<String> {
    if let Some(g) = guess {
        if let Some(i) = zones.iter().position(|z| z == g) {
            let z = zones.remove(i);
            zones.insert(0, z);
        }
    }
    zones
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_list() {
        let l = layouts();
        assert!(l.len() >= 50, "{}", l.len());
        assert_eq!(
            l[0],
            Layout {
                label: "English (US)".into(),
                keymap: "us".into(),
                im: "none".into(),
                xkb: "".into()
            }
        );
        assert!(l.iter().any(|r| r.keymap == "jp106" && r.im == "mozc"));
        assert!(l.iter().any(|r| r.im == "hangul" && r.xkb == "kr:kr104"));
        assert!(l.iter().any(|r| r.xkb == "la" && r.im == "none"));
        for r in &l {
            assert!(
                ["none", "mozc", "hangul", "pinyin", "chewing", "cangjie5"]
                    .contains(&r.im.as_str()),
                "{r:?}"
            );
            assert!(
                ["", "kr", "kr:kr104", "la"].contains(&r.xkb.as_str()),
                "{r:?}"
            );
            assert!(!r.keymap.is_empty() && !r.label.contains('\''), "{r:?}");
        }
    }

    #[test]
    fn usernames() {
        for ok in ["jonny", "_a", "a-b_1", "x$", "rootx"] {
            assert_eq!(check_username(ok), Ok(()), "{ok}");
        }
        for bad in ["", "Jonny", "1a", "-a", "a b", "a$b", "$", "æ"] {
            assert_eq!(check_username(bad), Err(UserErr::Invalid), "{bad}");
        }
        assert_eq!(check_username("root"), Err(UserErr::Reserved));
        assert_eq!(check_username("_talkd"), Err(UserErr::Reserved));
    }

    #[test]
    fn hostnames() {
        assert_eq!(slug("  Jonny's  ThinkPad (X1) "), "jonny-s-thinkpad-x1");
        assert_eq!(
            generate_hostname("jonny", "lenovo thinkpadx200"),
            "jonny-lenovo-thinkpadx200"
        );
        assert_eq!(generate_hostname("jonny", "  "), "jonny-omarchy");
        assert_eq!(generate_hostname("___", " "), "omarchy");
        assert!(hostname_ok("a") && !hostname_ok("-a") && !hostname_ok(&"a".repeat(64)));
    }

    #[test]
    fn hardware() {
        let d = std::env::temp_dir().join(format!("hw{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let w = |f: &str, s: &str| std::fs::write(d.join(f), s).unwrap();
        w("sys_vendor", "LENOVO\n");
        w("product_version", "ThinkPad X200\n");
        let dir = d.to_str().unwrap();
        assert_eq!(hardware_name(dir, "/nonexistent"), "lenovo thinkpadx200");
        w("sys_vendor", "ASUSTeK COMPUTER INC.\n");
        w("product_name", "ASUS Zenbook 14 (UX3405MA) extra\n");
        assert_eq!(hardware_name(dir, "/nonexistent"), "asus zenbook14");
        w("sys_vendor", "QEMU\n");
        assert_eq!(hardware_name(dir, "/nonexistent"), "vm");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn zone_order() {
        let z = vec!["A".to_string(), "B".into(), "C".into()];
        assert_eq!(order_zones(z.clone(), Some("C")), ["C", "A", "B"]);
        assert_eq!(order_zones(z.clone(), Some("X")), ["A", "B", "C"]);
    }
}
