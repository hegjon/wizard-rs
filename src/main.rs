//! omarchy-wizard-rs: the configurator's disk screens (disk_form, install_mode_form,
//! confirm_disk_overwrite / select_installation) as one Rust program; `setup` (flow.rs) is the
//! whole prompt flow in front of them.
//!
//! A drop-in twin of ~/Work/wizard-port's omarchy-wizard-proto (Go, Bubble Tea + huh): same flags,
//! same i18n/<code>.json catalogs, same screens and keys, same output contract:
//!   stdout: {"disk":"/dev/sda","install_target":"full_disk"}   (only on success)
//!   exit:   0 chosen, 1 abort (prints abort.default to stderr), 130 Ctrl+C
//!
//! Drawing: ratatui + crossterm to /dev/tty (as gum's UI goes), so `r=$(prog)` captures only
//! the answer. No gum, and no terminal query (no OSC 11, no DA1), so nothing waits on a console
//! that does not answer.
mod emit;
mod flow;
mod form;
mod i18n;
mod ui;

use i18n::Iso;
use ui::{Ui, R};

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::process::{exit, Command};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::OnceLock;

use ratatui::crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::crossterm::{cursor, execute};
use ratatui::prelude::{CrosstermBackend, Terminal};
use ratatui::style::Color;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

// ---------------------------------------------------------------- disks

#[derive(Clone, Default)]
struct Dev {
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
fn disks(fixture: &str, t: &Iso) -> Result<Vec<Dev>, String> {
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

/// The logo; exits when the file can't be read.
fn load_logo(path: &str) -> ui::Logo {
    let lines = match std::fs::read_to_string(path) {
        Ok(s) => s
            .trim_end_matches('\n')
            .split('\n')
            .map(String::from)
            .collect::<Vec<_>>(),
        Err(e) => {
            eprintln!("{path}: {e}");
            exit(1)
        }
    };
    let width = lines
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(0);
    ui::Logo {
        path: path.into(),
        lines,
        width,
    }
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

// ---------------------------------------------------------------- terminal

/// ratatui over crossterm, drawing to /dev/tty (as gum does) so `r=$(prog)` gets only the answer.
/// crossterm takes raw mode and keys from stdin (or /dev/tty when stdin is not a terminal) and
/// the size from a TIOCGWINSZ ioctl; nothing here sends a terminal query (no OSC 11, no DA1).
type Term = Terminal<CrosstermBackend<File>>;

static TTY_FD: AtomicI32 = AtomicI32::new(-1);
static SAVED: OnceLock<libc::termios> = OnceLock::new();
const LEAVE_UI: &str = "\x1b[?25h\x1b[?1049l";

/// Undoes open_term: cooked mode, cursor back, off the alternate screen.
fn leave(term: &mut Term) {
    let _ = terminal::disable_raw_mode();
    let _ = execute!(term.backend_mut(), cursor::Show, LeaveAlternateScreen);
}

fn open_term() -> std::io::Result<Term> {
    let mut f = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
    let fd = f.as_raw_fd();
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) == 0 {
            let _ = SAVED.set(t);
        }
    }
    TTY_FD.store(fd, Ordering::SeqCst);
    // a killed wizard must not leave the console raw and on the alternate screen
    let h = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    unsafe {
        for s in [libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            libc::signal(s, h);
        }
    }
    std::panic::set_hook(Box::new(|i| {
        restore(TTY_FD.load(Ordering::SeqCst));
        eprintln!("{i}");
    }));
    terminal::enable_raw_mode()?;
    execute!(f, EnterAlternateScreen, cursor::Hide)?;
    Terminal::new(CrosstermBackend::new(f))
}

fn restore(fd: i32) {
    if fd < 0 {
        return;
    }
    unsafe {
        libc::write(fd, LEAVE_UI.as_ptr().cast(), LEAVE_UI.len());
        if let Some(t) = SAVED.get() {
            libc::tcsetattr(fd, libc::TCSAFLUSH, t);
        }
    }
}

extern "C" fn on_signal(sig: libc::c_int) {
    restore(TTY_FD.load(Ordering::SeqCst)); // write(2) and tcsetattr(3) are async-signal-safe
    unsafe { libc::_exit(128 + sig) };
}

// ---------------------------------------------------------------- screens

#[derive(Clone, Copy, PartialEq)]
enum Scr {
    Disk,
    Mode,
    Confirm,
}

/// A disk screen's prompt: a list (with each item's value) or the overwrite confirm.
enum Widget {
    Select(ui::Choose, Vec<String>),
    Confirm(ui::Confirm),
}

struct Wizard {
    t: Iso,
    uefi: String,
    free: String,
    disks: Vec<Dev>,
    only: bool,
    scr: Scr,
    intro: Vec<(String, Color)>, // the text above the prompt, blank-line separated
    w: Widget,
    disk: String,
    mode: String,
    mode_ask: bool,
    done: Option<Result<String, i32>>, // Ok(install_target) | Err(exit code)
    /// `$OMARCHY_DISK_NOTICE` (the configurator's --disk-notice): firmware notice and
    /// shared-ESP warning lines for the overwrite confirm
    notice_cmd: String,
    language: String,
    /// the firmware lines, staged once
    firmware: Option<Vec<(String, Color)>>,
}

/// Word wrap to `w` columns (huh wraps titles to the form width).
fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for word in s.split(' ') {
        let cw = UnicodeWidthStr::width(cur.as_str());
        let ww = UnicodeWidthStr::width(word);
        if !cur.is_empty() && cw + 1 + ww > w {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    lines.push(cur);
    lines
}

fn truncate(s: &str, w: usize) -> String {
    if UnicodeWidthStr::width(s) <= w {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.chars() {
        if UnicodeWidthStr::width(out.as_str())
            + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)
            + 1
            > w
        {
            break;
        }
        out.push(c);
    }
    out + "…"
}

impl Wizard {
    fn new(t: Iso, uefi: String, free: String, disks: Vec<Dev>) -> Wizard {
        Wizard {
            t,
            uefi,
            free,
            disks,
            only: false,
            scr: Scr::Disk,
            intro: vec![],
            w: Widget::Select(ui::Choose::new(String::new(), vec![], 0, 0), vec![]),
            disk: String::new(),
            mode: String::new(),
            mode_ask: false,
            done: None,
            notice_cmd: std::env::var("OMARCHY_DISK_NOTICE").unwrap_or_default(),
            language: String::new(),
            firmware: None,
        }
    }

    /// One paragraph of text and a blank line above the prompt.
    fn say(&mut self, text: String) {
        self.intro = vec![(text, ui::NORMAL), (String::new(), ui::NORMAL)];
    }

    /// A huh-style list: the cursor stops at the ends.
    fn select(&mut self, title: String, opts: Vec<(String, String)>, value: &str) {
        let cur = opts.iter().position(|o| o.1 == value).unwrap_or(0);
        let (labels, values) = opts.into_iter().unzip();
        let mut c = ui::Choose::new(title, labels, cur, usize::MAX);
        c.gum = false;
        self.w = Widget::Select(c, values);
    }

    /// disk_form: skipped (only_disk) with one candidate.
    fn to_disk(&mut self) {
        if self.disks.len() == 1 {
            self.disk = self.disks[0].name.clone();
            self.only = true;
            return self.to_mode_or_confirm();
        }
        self.scr = Scr::Disk;
        self.say(self.t.t("disk.intro", &[]));
        let opts = self
            .disks
            .iter()
            .map(|d| (disk_info(d), d.name.clone()))
            .collect();
        let (title, cur) = (self.t.t("disk.header", &[]), self.disk.clone());
        self.select(title, opts, &cur);
    }

    /// select_installation's loop head: the mode picker, or straight to the confirm.
    fn to_mode_or_confirm(&mut self) {
        // requires_full_disk_install: no partition table or no free region
        if !has_free_region(&self.disk, &self.free) {
            self.mode = "full_disk".into();
            self.mode_ask = false;
            return self.to_confirm();
        }
        // install_mode_form: free space is UEFI-only; a single choice is no choice
        let mut choices = vec!["full_disk"];
        if uefi(&self.uefi) {
            choices.push("free_space");
        }
        if !self.only {
            choices.push("other_disk");
        }
        if choices.len() == 1 {
            self.mode = "full_disk".into();
            self.mode_ask = false;
            return self.to_confirm();
        }
        let label = |c: &str| match c {
            "full_disk" => self.t.t("mode.fullDisk", &[]),
            "free_space" => self.t.t("mode.freeSpace", &[]),
            _ => self.t.t("mode.otherDisk", &[]),
        };
        let opts = choices.iter().map(|c| (label(c), c.to_string())).collect();
        self.mode_ask = true;
        self.scr = Scr::Mode;
        self.say(self.t.t("mode.intro", &[]));
        let title = self.t.t("mode.header", &[&self.disk]);
        self.select(title, opts, "full_disk");
    }

    /// confirm_disk_overwrite's notices, from the configurator: `fw\t…` lines (the first in red,
    /// as render_firmware_notice), then `warn\t…` (red) and `detail\t…` for a shared ESP.
    fn notices(&mut self) -> (Vec<(String, Color)>, bool) {
        if self.notice_cmd.is_empty() {
            return (vec![], false);
        }
        let want_fw = self.firmware.is_none();
        let out = std::process::Command::new(&self.notice_cmd)
            .args(["--disk-notice", &self.disk])
            .env("language", &self.language)
            .env("only_disk", self.only.to_string())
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
        if want_fw {
            if !fw.is_empty() {
                fw.push((String::new(), ui::NORMAL));
            }
            self.firmware = Some(fw);
        }
        let shared = !warn.is_empty();
        if shared {
            warn.push((String::new(), ui::NORMAL));
        }
        let mut lines = self.firmware.clone().unwrap_or_default();
        lines.extend(warn);
        (lines, shared)
    }

    fn to_confirm(&mut self) {
        let d = self
            .disks
            .iter()
            .find(|d| d.name == self.disk)
            .cloned()
            .unwrap_or_default();
        self.scr = Scr::Confirm;
        let (mut lines, shared) = self.notices();
        self.say(self.t.t("overwrite.warning", &[]));
        lines.append(&mut self.intro);
        self.intro = lines;
        let mut c = ui::Confirm::new(
            self.t.t("overwrite.prompt", &[&disk_info(&d)]),
            self.t.t("install.yes", &[]),
            self.t.t("common.change", &[]),
        );
        c.center = true;
        // gum confirm --default=false under a shared-ESP warning
        c.val = !shared;
        self.w = Widget::Confirm(c);
    }

    /// Esc: the disk list asks again; the mode picker goes back to the disk list
    /// ("other_disk"); on the confirm it is a "No".
    fn back(&mut self) {
        match self.scr {
            Scr::Disk => self.to_disk(),
            Scr::Mode => {
                self.mode = "other_disk".into();
                self.after_mode()
            }
            Scr::Confirm => self.next(String::new(), false),
        }
    }

    /// Enter: `v` is the list's value, `yes` the confirm's answer.
    fn next(&mut self, v: String, yes: bool) {
        match self.scr {
            Scr::Disk => {
                self.disk = v;
                self.to_mode_or_confirm()
            }
            Scr::Mode => {
                self.mode = v;
                self.after_mode()
            }
            Scr::Confirm if yes => self.done = Some(Ok(self.mode.clone())),
            Scr::Confirm if self.mode_ask => self.to_mode_or_confirm(),
            Scr::Confirm if self.only => self.done = Some(Err(1)),
            Scr::Confirm => self.to_disk(),
        }
    }

    fn after_mode(&mut self) {
        match self.mode.as_str() {
            "other_disk" => self.to_disk(),
            // run_partition_decide is out of the prototype's scope
            "free_space" => self.done = Some(Ok("free_space".into())),
            _ => self.to_confirm(),
        }
    }

    /// Run the screens from the disk list until one of them finishes the wizard; Ctrl+C is exit 130.
    fn run(&mut self, ui: &mut Ui) {
        self.to_disk();
        while self.done.is_none() {
            let r = match &mut self.w {
                Widget::Select(c, values) => {
                    ui.run(&self.intro, c).map(|i| (values[i].clone(), false))
                }
                Widget::Confirm(c) => ui.run(&self.intro, c).map(|yes| (String::new(), yes)),
            };
            match r {
                R::Ok((v, yes)) => self.next(v, yes),
                R::Back => self.back(),
                R::Sig => self.done = Some(Err(130)),
            }
        }
    }
}

// ---------------------------------------------------------------- main

fn flags() -> HashMap<String, String> {
    let mut f: HashMap<String, String> = [
        ("lang", "en"),
        ("i18n", "/usr/share/omarchy-iso/i18n"),
        ("logo", "/usr/share/omarchy/logo.txt"),
        ("lsblk", ""),
        ("uefi", "auto"),
        ("free", "auto"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let sub = std::env::args().nth(1).is_some_and(|a| a == "setup") as usize;
    let mut a = std::env::args().skip(1 + sub);
    while let Some(arg) = a.next() {
        let k = arg.trim_start_matches('-');
        let (k, v) = match k.split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (k.to_string(), None),
        };
        if !f.contains_key(&k) || !arg.starts_with('-') {
            eprintln!("usage: omarchy-wizard-rs [-lang en] [-i18n DIR] [-logo FILE] [-lsblk FIXTURE.json] [-uefi auto|yes|no] [-free auto|yes|no]");
            exit(2);
        }
        let v = v.or_else(|| a.next()).unwrap_or_else(|| {
            eprintln!("flag needs an argument: -{k}");
            exit(2)
        });
        f.insert(k, v);
    }
    f
}

/// `omarchy-wizard-rs emit full_disk|free_space`: the dry-run printout from the configurator's
/// variables in the environment (the parity test feeds bash and this the same values).
fn emit_main(target: &str) -> ! {
    let e = |k: &str| std::env::var(k).unwrap_or_default();
    let n = |k: &str| {
        e(k).parse::<i64>().unwrap_or_else(|_| {
            eprintln!("{k}: not a number");
            exit(2)
        })
    };
    let a = emit::Answers {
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
    let b = emit::Build {
        kernel: e("kernel_choice"),
        arch: e("iso_arch"),
        settings_package: e("OMARCHY_SETTINGS_PACKAGE"),
        runtime_package: e("OMARCHY_RUNTIME_PACKAGE"),
    };
    let t = match target {
        "full_disk" => emit::Target::FullDisk {
            disk: e("disk"),
            size: n("disk_size"),
        },
        "free_space" => emit::Target::FreeSpace {
            disk: e("disk"),
            plan: emit::FreePlan {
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
    let conf = emit::user_configuration(&a, &b, &t).unwrap_or_else(|e| {
        eprintln!("emit: {e}");
        exit(1)
    });
    print!(
        "User Configuration:\n{conf}\n\nUser Credentials:\n{}",
        emit::user_credentials(&a)
    );
    exit(0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("emit") {
        emit_main(args.get(2).map(String::as_str).unwrap_or(""));
    }
    if args.get(1).map(String::as_str) == Some("setup") {
        flow::main();
    }
    let f = flags();
    let t = Iso::read(&f["i18n"], &f["lang"]);
    let logo = load_logo(&f["logo"]);
    let disks = disks(&f["lsblk"], &t).unwrap_or_else(|m| {
        eprintln!("{m}");
        exit(1)
    });

    let mut term = open_term().unwrap_or_else(|e| {
        eprintln!("/dev/tty: {e}");
        exit(1)
    });
    let mut wz = Wizard::new(t, f["uefi"].clone(), f["free"].clone(), disks);
    wz.run(&mut Ui {
        term: &mut term,
        logo: &logo,
    });
    leave(&mut term);
    drop(term);
    match wz.done.unwrap() {
        Ok(target) => {
            let out = serde_json::json!({"disk": wz.disk, "install_target": target});
            println!("{out}");
        }
        Err(code) => {
            if code == 1 {
                eprintln!("{}", wz.t.t("abort.default", &[]));
            }
            exit(code)
        }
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
