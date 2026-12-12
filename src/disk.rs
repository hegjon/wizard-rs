//! The disk screens (disk_form, install_mode_form, confirm_disk_overwrite / select_installation)
//! and what they list: lsblk's tree, the install candidates and each disk's description.
use crate::i18n::Catalog;
use crate::ui::{self, Choose, Confirm, Stop, Ui};
use ratatui::style::Color;
use serde_json::Value;
use std::process::Command;

#[derive(Clone, Default)]
pub struct Dev {
    name: String,
    typ: String,
    size: i64,
    rm: bool,
    tran: String,
    vendor: String,
    model: String,
    fstype: String,
    mountpoint: String,
    children: Vec<Dev>,
}

// lsblk -J prints numbers and booleans as strings or JSON values depending on its version.
fn jstr(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn dev_from(v: &Value) -> Dev {
    let rm = jstr(v, "rm");
    Dev {
        name: jstr(v, "name"),
        typ: jstr(v, "type"),
        size: jstr(v, "size").parse().unwrap_or(0),
        rm: rm == "true" || rm == "1",
        tran: jstr(v, "tran"),
        vendor: jstr(v, "vendor"),
        model: jstr(v, "model"),
        fstype: jstr(v, "fstype"),
        mountpoint: jstr(v, "mountpoint"),
        children: v
            .get("children")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(dev_from).collect())
            .unwrap_or_default(),
    }
}

const LSBLK_COLS: &str = "NAME,TYPE,SIZE,RM,TRAN,VENDOR,MODEL,PKNAME,FSTYPE,MOUNTPOINT,PTTYPE";

/// install_disk_candidates for this machine (or `fixture`), with the message to exit on
/// when lsblk fails or there is nothing to install to.
pub fn disks(fixture: &str, t: &Catalog) -> Result<Vec<Dev>, String> {
    let devs = read_disks(fixture).map_err(|e| format!("lsblk: {e}"))?;
    let exclude = if fixture.is_empty() {
        boot_disk(&devs)
    } else {
        String::new()
    };
    let disks = candidates(&devs, &exclude);
    if disks.is_empty() {
        return Err(t.t("disk.none", &[]));
    }
    Ok(disks)
}

/// One lsblk run for the whole tree, where get_disk_info runs four per disk.
fn read_disks(fixture: &str) -> Result<Vec<Dev>, String> {
    let out = if fixture.is_empty() {
        Command::new("lsblk")
            .args(["-J", "-b", "-p", "-o", LSBLK_COLS])
            .output()
            .map_err(|e| e.to_string())?
            .stdout
    } else {
        std::fs::read(fixture).map_err(|e| e.to_string())?
    };
    let doc: Value = serde_json::from_slice(&out).map_err(|e| e.to_string())?;
    Ok(doc
        .get("blockdevices")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(dev_from).collect())
        .unwrap_or_default())
}

fn is_disk_name(n: &str) -> bool {
    let Some(r) = n.strip_prefix("/dev/") else {
        return false;
    };
    ["sd", "hd", "vd", "nvme", "mmcblk", "xv"]
        .iter()
        .any(|p| r.starts_with(p))
}

/// /dev/mmcblkN(bootN|rpmb)
fn is_mmc_aux(n: &str) -> bool {
    let Some(r) = n.strip_prefix("/dev/mmcblk") else {
        return false;
    };
    let rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.len() < r.len()
        && (rest == "rpmb"
            || rest
                .strip_prefix("boot")
                .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())))
}

/// install_disk_candidates: internal disks first, then lsblk order, minus the boot media.
fn candidates(devs: &[Dev], exclude: &str) -> Vec<Dev> {
    let mut cs: Vec<(u8, Dev)> = devs
        .iter()
        .filter(|d| d.typ == "disk" && d.size > 0 && d.name != exclude)
        .filter(|d| is_disk_name(&d.name) && !is_mmc_aux(&d.name))
        .map(|d| {
            let devtype = std::fs::read_to_string(format!(
                "/sys/block/{}/device/type",
                d.name.trim_start_matches("/dev/")
            ))
            .unwrap_or_default();
            let ext = d.rm || d.tran == "usb" || devtype.trim() == "SD";
            (ext as u8, d.clone())
        })
        .collect();
    cs.sort_by_key(|c| c.0); // stable: lsblk order within a group
    cs.into_iter().map(|c| c.1).collect()
}

/// lsblk's human size (-dno SIZE): binary units, one decimal, ".0" dropped.
fn human_size(b: i64) -> String {
    let units = ["B", "K", "M", "G", "T", "P"];
    let (mut f, mut i) = (b as f64, 0);
    while f >= 1024.0 && i < units.len() - 1 {
        f /= 1024.0;
        i += 1;
    }
    if i == 0 {
        return format!("{b}B");
    }
    let s = format!("{f:.1}");
    format!("{}{}", s.strip_suffix(".0").unwrap_or(&s), units[i])
}

/// get_disk_info: "/dev/sda (119.2G) - SAMSUNG SSD PM830 [ext4(/), swap]".
fn disk_info(d: &Dev) -> String {
    let label = match (d.vendor.as_str(), d.model.as_str()) {
        (v, m) if !v.is_empty() && !m.is_empty() => {
            if m.contains(v) {
                m.to_string()
            } else {
                format!("{v} {m}")
            }
        }
        ("", m) if !m.is_empty() => m.to_string(),
        (v, _) => v.to_string(),
    };
    let mut s = format!("{} ({})", d.name, human_size(d.size));
    if !label.is_empty() {
        s += &format!(" - {label}");
    }
    fn walk(ch: &[Dev], parts: &mut Vec<String>) {
        for p in ch {
            if p.typ == "part" {
                let mut fs = if p.fstype.is_empty() {
                    "unknown".into()
                } else {
                    p.fstype.clone()
                };
                if !p.mountpoint.is_empty() {
                    fs += &format!("({})", p.mountpoint);
                }
                parts.push(fs);
            }
            walk(&p.children, parts);
        }
    }
    let mut parts = vec![];
    walk(&d.children, &mut parts);
    if !parts.is_empty() {
        s += &format!(" [{}]", parts.join(", "));
    }
    s
}

/// largest_free_region: parted's free list; none means a full disk install.
fn has_free_region(disk: &str, ov: &str) -> bool {
    if ov != "auto" {
        return ov == "yes";
    }
    let Ok(o) = Command::new("parted")
        .args(["-ms", disk, "unit", "B", "print", "free"])
        .output()
    else {
        return false;
    };
    if !o.status.success() {
        return false;
    }
    String::from_utf8_lossy(&o.stdout).lines().any(|l| {
        let f: Vec<&str> = l.trim_end_matches(';').split(':').collect();
        f.len() >= 5
            && f[f.len() - 1] == "free"
            && f[3]
                .trim_end_matches('B')
                .parse::<i64>()
                .is_ok_and(|n| n > 0)
    })
}

fn uefi(ov: &str) -> bool {
    if ov != "auto" {
        return ov == "yes";
    }
    std::path::Path::new("/sys/firmware/efi").is_dir()
}

fn boot_disk(devs: &[Dev]) -> String {
    let Ok(o) = Command::new("findmnt")
        .args(["-no", "SOURCE", "/run/archiso/bootmnt"])
        .output()
    else {
        return String::new();
    };
    let want = String::from_utf8_lossy(&o.stdout).trim().to_string();
    fn find(ds: &[Dev], top: &str, want: &str) -> Option<String> {
        for d in ds {
            let t = if top.is_empty() { d.name.as_str() } else { top };
            if d.name == want {
                return Some(t.to_string());
            }
            if let Some(r) = find(&d.children, t, want) {
                return Some(r);
            }
        }
        None
    }
    if want.is_empty() {
        String::new()
    } else {
        find(devs, "", &want).unwrap_or_default()
    }
}

// ---------------------------------------------------------------- screens

/// What the disk screens settle on.
pub struct Install {
    pub disk: String,
    /// install_target: full_disk or free_space
    pub target: &'static str,
    /// the one candidate disk, picked without a list (the configurator's only_disk)
    pub only: bool,
}

/// select_installation and what it works from.
pub struct Select<'a> {
    pub t: &'a Catalog,
    pub disks: &'a [Dev],
    /// -uefi and -free: auto, yes or no
    pub uefi: &'a str,
    pub free: &'a str,
    /// the installer's language, for the notice command
    pub language: &'a str,
}

/// A huh-style list under one paragraph of text: the cursor stops at the ends.
fn select(
    ui: &mut Ui,
    text: String,
    title: String,
    items: Vec<String>,
    cur: usize,
) -> Result<usize, Stop> {
    let mut c = Choose::new(title, items, cur, usize::MAX);
    c.gum = false;
    ui.run(&[(text, ui::NORMAL)], &mut c)
}

impl Select<'_> {
    /// select_installation: the disk, then its mode and the overwrite confirm, until one of
    /// them settles it. Err(Back) is a "No" to overwriting the only disk, Err(Sig) Ctrl+C.
    pub fn run(&self, ui: &mut Ui) -> Result<Install, Stop> {
        let only = self.disks.len() == 1;
        let mut firmware = None;
        let mut i = 0;
        loop {
            i = self.disk_form(ui, i)?;
            let disk = &self.disks[i];
            let install = |target| Install {
                disk: disk.name.clone(),
                target,
                only,
            };
            loop {
                let (target, asked) = self.install_mode_form(ui, &disk.name, only)?;
                match target {
                    "other_disk" => break,
                    // run_partition_decide is out of the prototype's scope
                    "free_space" => return Ok(install(target)),
                    _ => {}
                }
                if self.confirm_overwrite(ui, disk, only, &mut firmware)? {
                    return Ok(install(target));
                }
                // "No" goes back to the mode picker, else to the disk list; with neither to
                // go back to, it gives up
                if !asked {
                    if only {
                        return Err(Stop::Back);
                    }
                    break;
                }
            }
        }
    }

    /// disk_form: the picked disk's index. A single candidate is not asked about; Esc asks again.
    fn disk_form(&self, ui: &mut Ui, cur: usize) -> Result<usize, Stop> {
        if self.disks.len() == 1 {
            return Ok(0);
        }
        loop {
            let items = self.disks.iter().map(disk_info).collect();
            let (text, title) = (self.t.t("disk.intro", &[]), self.t.t("disk.header", &[]));
            match select(ui, text, title, items, cur) {
                Err(Stop::Back) => {}
                r => return r,
            }
        }
    }

    /// install_mode_form: the install target and whether it was asked for. Esc is "other_disk".
    fn install_mode_form(
        &self,
        ui: &mut Ui,
        disk: &str,
        only: bool,
    ) -> Result<(&'static str, bool), Stop> {
        // requires_full_disk_install: no partition table or no free region
        if !has_free_region(disk, self.free) {
            return Ok(("full_disk", false));
        }
        // free space is UEFI-only; a single choice is no choice
        let mut choices = vec![("full_disk", "mode.fullDisk")];
        if uefi(self.uefi) {
            choices.push(("free_space", "mode.freeSpace"));
        }
        if !only {
            choices.push(("other_disk", "mode.otherDisk"));
        }
        if choices.len() == 1 {
            return Ok(("full_disk", false));
        }
        let items = choices.iter().map(|c| self.t.t(c.1, &[])).collect();
        let (text, title) = (
            self.t.t("mode.intro", &[]),
            self.t.t("mode.header", &[disk]),
        );
        match select(ui, text, title, items, 0) {
            Ok(i) => Ok((choices[i].0, true)),
            Err(Stop::Back) => Ok(("other_disk", true)),
            Err(Stop::Sig) => Err(Stop::Sig),
        }
    }

    /// confirm_disk_overwrite's notices, from the configurator (`$OMARCHY_DISK_NOTICE`, its
    /// --disk-notice): `fw\t…` lines (the first in red, as render_firmware_notice), then
    /// `warn\t…` (red) and `detail\t…` for a shared ESP. The firmware lines are staged once,
    /// into `firmware`. Returns the lines and whether the ESP is shared.
    fn notices(
        &self,
        disk: &str,
        only: bool,
        firmware: &mut Option<Vec<(String, Color)>>,
    ) -> (Vec<(String, Color)>, bool) {
        let cmd = std::env::var("OMARCHY_DISK_NOTICE").unwrap_or_default();
        if cmd.is_empty() {
            return (vec![], false);
        }
        let want_fw = firmware.is_none();
        let out = Command::new(cmd)
            .args(["--disk-notice", disk])
            .env("language", self.language)
            .env("only_disk", only.to_string())
            .env("OMARCHY_NOTICE_FIRMWARE", if want_fw { "1" } else { "0" })
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let (mut fw, mut warn) = (vec![], vec![]);
        for l in out.lines() {
            let Some((k, v)) = l.split_once('\t') else {
                continue;
            };
            match k {
                "fw" => fw.push((
                    v.to_string(),
                    if fw.is_empty() { ui::RED } else { ui::NORMAL },
                )),
                "warn" => warn.push((v.to_string(), ui::RED)),
                "detail" => warn.push((v.to_string(), ui::NORMAL)),
                _ => {}
            }
        }
        if !fw.is_empty() {
            fw.push((String::new(), ui::NORMAL));
        }
        let mut lines = firmware.get_or_insert(fw).clone();
        let shared = !warn.is_empty();
        if shared {
            warn.push((String::new(), ui::NORMAL));
        }
        lines.extend(warn);
        (lines, shared)
    }

    /// confirm_disk_overwrite, under its notices. Esc is "No".
    fn confirm_overwrite(
        &self,
        ui: &mut Ui,
        disk: &Dev,
        only: bool,
        firmware: &mut Option<Vec<(String, Color)>>,
    ) -> Result<bool, Stop> {
        let (mut intro, shared) = self.notices(&disk.name, only, firmware);
        intro.push((self.t.t("overwrite.warning", &[]), ui::NORMAL));
        let mut c = Confirm::new(
            self.t.t("overwrite.prompt", &[&disk_info(disk)]),
            self.t.t("install.yes", &[]),
            self.t.t("common.change", &[]),
        );
        c.center = true;
        // gum confirm --default=false under a shared-ESP warning
        c.val = !shared;
        ui.run(&intro, &mut c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(human_size(128035676160), "119.2G");
        assert_eq!(human_size(32010928128), "29.8G");
        assert_eq!(human_size(1073741824), "1G");
        assert_eq!(human_size(512), "512B");
    }

    #[test]
    fn info_and_order() {
        let doc: Value = serde_json::from_str(include_str!("../fixtures/two.json")).unwrap();
        let devs: Vec<Dev> = doc["blockdevices"]
            .as_array()
            .unwrap()
            .iter()
            .map(dev_from)
            .collect();
        let c = candidates(&devs, "");
        assert_eq!(c.len(), 2);
        assert_eq!(
            disk_info(&c[0]),
            "/dev/sda (119.2G) - ATA SAMSUNG SSD PM830 [vfat(/boot), ext4(/)]"
        );
        assert_eq!(disk_info(&c[1]), "/dev/sdb (29.8G) - SanDisk Ultra");
        assert!(candidates(&devs, "/dev/sdb").len() == 1);
    }

    #[test]
    fn mmc() {
        assert!(is_mmc_aux("/dev/mmcblk0boot0"));
        assert!(is_mmc_aux("/dev/mmcblk0rpmb"));
        assert!(!is_mmc_aux("/dev/mmcblk0"));
    }
}
