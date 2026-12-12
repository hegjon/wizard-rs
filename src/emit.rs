//! user_configuration.json and user_credentials.json, byte for byte as the configurator writes them.
//!
//! The JSON is not rebuilt by hand: templates/*.in are the configurator's own heredocs, cut out of
//! it by awk (see PORT-NOTES.md), and `expand` does what bash does to an unquoted heredoc that
//! holds no backslash, backtick or $( ): `$name` and `${name:-default}` replaced, values not
//! rescanned. tests/emit-vs-bash.sh runs the bash functions and this side by side and diffs them.
use std::collections::HashMap;
use std::process::exit;

const FULL_DISK: &str = include_str!("../templates/full_disk.json.in");
const FREE_SPACE: &str = include_str!("../templates/free_space.json.in");
const DISK_ENCRYPTION: &str = include_str!("../templates/disk_encryption.in");

pub const MIB: i64 = 1024 * 1024;
pub const GIB: i64 = MIB * 1024;

/// The answers the prompts collect, under the configurator's variable names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answers {
    pub language: String,
    pub keyboard: String,
    pub keyboard_label: String,
    pub keyboard_input_method: String,
    pub keyboard_xkb_layout: String,
    pub defer_provisioning: bool,
    pub timezone: String,
    pub username: String,
    pub password: String,
    pub password_hash: String,
    pub hostname: String,
}

/// What the ISO build decides: detect_kernel, iso_arch, the package names.
#[derive(Clone, Debug)]
pub struct Build {
    pub kernel: String,
    pub arch: String,
    pub settings_package: String,
    pub runtime_package: String,
}

/// run_partition_decide's plan for a free-space install.
#[derive(Clone, Debug, Default)]
pub struct FreePlan {
    pub needs_mklabel: bool,
    pub efi_start_b: i64,
    pub efi_end_b: i64,
    pub root_start_b: i64,
    pub root_end_b: i64,
}

pub enum Target {
    /// disk size in bytes (lsblk -bdno SIZE)
    FullDisk {
        disk: String,
        size: i64,
    },
    FreeSpace {
        disk: String,
        plan: FreePlan,
    },
}

/// bash's expansion of an unquoted heredoc body without \, ` or $( ).
pub fn expand(tpl: &str, vars: &HashMap<&str, String>) -> Result<String, String> {
    let mut out = String::with_capacity(tpl.len() + 512);
    let mut rest = tpl;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let ident = |s: &str| {
            s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(s.len())
        };
        if let Some(b) = rest.strip_prefix('{') {
            let end = b.find('}').ok_or("unclosed ${")?;
            let body = &b[..end];
            let (name, default) = match body.split_once(":-") {
                Some((n, d)) => (n, Some(d)),
                None => (body, None),
            };
            let v = vars
                .get(name)
                .ok_or(format!("template variable {name} unset"))?;
            out.push_str(match default {
                Some(d) if v.is_empty() => d,
                _ => v,
            });
            rest = &b[end + 1..];
        } else {
            let n = ident(rest);
            if n == 0 {
                out.push('$');
                continue;
            }
            let name = &rest[..n];
            out.push_str(
                vars.get(name)
                    .ok_or(format!("template variable {name} unset"))?,
            );
            rest = &rest[n..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// `echo -n "$s" | jq -Rsa`: a JSON string with everything outside printable ASCII escaped.
/// echo takes a lone "-n", "-e", "-neE"... as its options and prints nothing; so does this.
pub fn jq_rsa(s: &str) -> String {
    let s = if s.len() > 1
        && s.starts_with('-')
        && s[1..].chars().all(|c| matches!(c, 'n' | 'e' | 'E'))
    {
        ""
    } else {
        s
    };
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\u{8}' => o.push_str("\\b"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\u{c}' => o.push_str("\\f"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                o.push_str(&format!("\\u{:04x}", c as u32))
            }
            c if c.is_ascii() => o.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    o.push_str(&format!("\\u{:04x}", u));
                }
            }
        }
    }
    o.push('"');
    o
}

fn efi_binary(arch: &str) -> &'static str {
    if arch == "aarch64" {
        "limine_aa64.efi"
    } else {
        "limine_x64.efi"
    }
}

fn custom_servers(arch: &str) -> &'static str {
    if arch == "aarch64" {
        r#"            {"url": "https://arm-mirror.omarchy.org/$arch/$repo"}"#
    } else {
        r#"            {"url": "https://mirror.omarchy.org/$repo/os/$arch"},
            {"url": "https://mirror.rackspace.com/archlinux/$repo/os/$arch"},
            {"url": "https://geo.mirror.pkgbuild.com/$repo/os/$arch"}"#
    }
}

pub fn user_configuration(a: &Answers, b: &Build, t: &Target) -> Result<String, String> {
    let mut v: HashMap<&str, String> = HashMap::new();
    v.insert("keyboard_input_method", a.keyboard_input_method.clone());
    v.insert("keyboard_xkb_layout", a.keyboard_xkb_layout.clone());
    v.insert("language", a.language.clone());
    v.insert("defer_provisioning", a.defer_provisioning.to_string());
    v.insert("limine_efi_binary", efi_binary(&b.arch).into());
    v.insert("kernel_choice", b.kernel.clone());
    v.insert("hostname", a.hostname.clone());
    v.insert("timezone", a.timezone.clone());
    v.insert("keyboard", a.keyboard.clone());
    v.insert("archinstall_custom_servers", custom_servers(&b.arch).into());
    v.insert("OMARCHY_SETTINGS_PACKAGE", b.settings_package.clone());
    v.insert("OMARCHY_RUNTIME_PACKAGE", b.runtime_package.clone());
    match t {
        Target::FullDisk { disk, size } => {
            let disk_in_mib = size / MIB * MIB;
            let (boot_start, boot_size) = (MIB, 2 * GIB);
            let main_start = boot_size + boot_start;
            let main_size = disk_in_mib - main_start - MIB;
            let pw_line = if a.defer_provisioning {
                String::new()
            } else {
                format!(
                    ",\n            \"encryption_password\": {}",
                    jq_rsa(&a.password)
                )
            };
            let mut ev = HashMap::new();
            ev.insert("encryption_password_line", pw_line);
            // $(cat <<EOF) drops the trailing newlines
            let enc = expand(DISK_ENCRYPTION, &ev)?
                .trim_end_matches('\n')
                .to_string();
            v.insert("disk", disk.clone());
            v.insert("boot_partition_size", boot_size.to_string());
            v.insert("boot_partition_start", boot_start.to_string());
            v.insert("main_partition_size", main_size.to_string());
            v.insert("main_partition_start", main_start.to_string());
            v.insert("disk_encryption_config", enc);
            expand(FULL_DISK, &v)
        }
        Target::FreeSpace { disk, plan } => {
            v.insert("disk", disk.clone());
            v.insert("needs_mklabel", plan.needs_mklabel.to_string());
            v.insert("EFI_START_B", plan.efi_start_b.to_string());
            v.insert("EFI_END_B", plan.efi_end_b.to_string());
            v.insert("ROOT_START_B", plan.root_start_b.to_string());
            v.insert("ROOT_END_B", plan.root_end_b.to_string());
            expand(FREE_SPACE, &v)
        }
    }
}

pub fn user_credentials(a: &Answers) -> String {
    if a.defer_provisioning {
        return "{\n    \"users\": []\n}\n".into();
    }
    let (p, h, u) = (
        jq_rsa(&a.password),
        jq_rsa(&a.password_hash),
        jq_rsa(&a.username),
    );
    format!(
        "{{\n    \"encryption_password\": {p},\n    \"root_enc_password\": {h},\n    \"users\": [\n        {{\n            \"enc_password\": {h},\n            \"groups\": [],\n            \"sudo\": true,\n            \"username\": {u}\n        }}\n    ]\n}}\n"
    )
}

/// `omarchy-wizard-rs emit full_disk|free_space`: the dry-run printout from the configurator's
/// variables in the environment (the parity test feeds bash and this the same values).
pub fn main(target: &str) -> ! {
    let e = |k: &str| std::env::var(k).unwrap_or_default();
    let n = |k: &str| {
        e(k).parse::<i64>().unwrap_or_else(|_| {
            eprintln!("{k}: not a number");
            exit(2)
        })
    };
    let a = Answers {
        language: e("language"),
        keyboard: e("keyboard"),
        keyboard_label: e("keyboard_label"),
        keyboard_input_method: e("keyboard_input_method"),
        keyboard_xkb_layout: e("keyboard_xkb_layout"),
        defer_provisioning: e("defer_provisioning") == "true",
        timezone: e("timezone"),
        username: e("username"),
        password: e("password"),
        password_hash: e("password_hash"),
        hostname: e("hostname"),
    };
    let b = Build {
        kernel: e("kernel_choice"),
        arch: e("iso_arch"),
        settings_package: e("OMARCHY_SETTINGS_PACKAGE"),
        runtime_package: e("OMARCHY_RUNTIME_PACKAGE"),
    };
    let t = match target {
        "full_disk" => Target::FullDisk {
            disk: e("disk"),
            size: n("disk_size"),
        },
        "free_space" => Target::FreeSpace {
            disk: e("disk"),
            plan: FreePlan {
                needs_mklabel: e("needs_mklabel") == "true",
                efi_start_b: n("EFI_START_B"),
                efi_end_b: n("EFI_END_B"),
                root_start_b: n("ROOT_START_B"),
                root_end_b: n("ROOT_END_B"),
            },
        },
        _ => {
            eprintln!("emit: full_disk or free_space");
            exit(2)
        }
    };
    let conf = user_configuration(&a, &b, &t).unwrap_or_else(|e| {
        eprintln!("emit: {e}");
        exit(1)
    });
    print!(
        "User Configuration:\n{conf}\n\nUser Credentials:\n{}",
        user_credentials(&a)
    );
    exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers() -> Answers {
        Answers {
            language: "nb".into(),
            keyboard: "no-latin1".into(),
            keyboard_label: "Norwegian".into(),
            keyboard_input_method: "none".into(),
            timezone: "Europe/Oslo".into(),
            username: "jonny".into(),
            password: "pa\"ss\\ø😀".into(),
            password_hash: "$6$salt$hash".into(),
            hostname: "jonny-lenovo-thinkpadx200".into(),
            ..Default::default()
        }
    }

    fn build() -> Build {
        Build {
            kernel: "linux-omarchy".into(),
            arch: "x86_64".into(),
            settings_package: "omarchy-settings".into(),
            runtime_package: "omarchy".into(),
        }
    }

    #[test]
    fn templates_have_nothing_bash_would_treat_specially() {
        for t in [FULL_DISK, FREE_SPACE, DISK_ENCRYPTION] {
            assert!(!t.contains('\\') && !t.contains('`') && !t.contains("$("));
        }
    }

    #[test]
    fn every_variable_is_filled_and_json_parses() {
        let a = answers();
        for t in [
            Target::FullDisk {
                disk: "/dev/sda".into(),
                size: 128_035_676_160,
            },
            Target::FreeSpace {
                disk: "/dev/nvme0n1".into(),
                plan: FreePlan {
                    needs_mklabel: true,
                    ..Default::default()
                },
            },
        ] {
            let s = user_configuration(&a, &build(), &t).unwrap();
            let j: serde_json::Value = serde_json::from_str(&s).unwrap();
            assert_eq!(j["omarchy_install"]["language"], "nb");
        }
        let c: serde_json::Value = serde_json::from_str(&user_credentials(&a)).unwrap();
        assert_eq!(c["encryption_password"], "pa\"ss\\ø😀");
    }

    #[test]
    fn jq_escapes() {
        assert_eq!(
            jq_rsa("a\"b\\c\n\u{1}\u{7f}ø😀"),
            r#""a\"b\\c\n\u0001\u007f\u00f8\ud83d\ude00""#
        );
        assert_eq!(jq_rsa("-n"), "\"\"");
        assert_eq!(jq_rsa("-"), "\"-\"");
        assert_eq!(jq_rsa("-nx"), "\"-nx\"");
    }
}
