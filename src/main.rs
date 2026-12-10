//! omarchy-wizard-rs: the configurator's disk screens (disk_form, install_mode_form,
//! confirm_disk_overwrite / select_installation) as one Rust program, without a TUI framework.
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
mod form;
mod i18n;
mod ui;
mod flow;

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::process::{exit, Command};
use std::sync::atomic::{AtomicI32, Ordering};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::crossterm::{cursor, execute};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::prelude::{CrosstermBackend, Frame, Terminal};
use ratatui::style::{Color, Style};
use ratatui::text::Line;
use ratatui::widgets::{HighlightSpacing, List, ListItem, ListState, Paragraph};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

// ---------------------------------------------------------------- i18n

struct Catalog(HashMap<String, String>);

impl Catalog {
    fn load(dir: &str, code: &str) -> Catalog {
        let mut m = HashMap::new();
        for f in [format!("{dir}/en.json"), format!("{dir}/{code}.json")] {
            if let Ok(Value::Object(o)) = std::fs::read(&f)
                .map_err(|_| ())
                .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
            {
                for (k, v) in o {
                    if let Value::String(s) = v {
                        m.insert(k, s);
                    }
                }
            }
        }
        Catalog(m)
    }

    /// i18n.sh's t: the key itself when missing, %1.. filled from args.
    fn t(&self, k: &str, args: &[&str]) -> String {
        let mut s = self.0.get(k).cloned().unwrap_or_else(|| k.to_string());
        for (i, a) in args.iter().enumerate() {
            s = s.replace(&format!("%{}", i + 1), a);
        }
        s
    }
}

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
    let Some(r) = n.strip_prefix("/dev/") else { return false };
    ["sd", "hd", "vd", "nvme", "mmcblk", "xv"].iter().any(|p| r.starts_with(p))
}

/// /dev/mmcblkN(bootN|rpmb)
fn is_mmc_aux(n: &str) -> bool {
    let Some(r) = n.strip_prefix("/dev/mmcblk") else { return false };
    let rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.len() < r.len()
        && (rest == "rpmb"
            || rest.strip_prefix("boot").is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())))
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
            if m.contains(v) { m.to_string() } else { format!("{v} {m}") }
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
                let mut fs = if p.fstype.is_empty() { "unknown".into() } else { p.fstype.clone() };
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
    let Ok(o) = Command::new("parted").args(["-ms", disk, "unit", "B", "print", "free"]).output() else {
        return false;
    };
    if !o.status.success() {
        return false;
    }
    String::from_utf8_lossy(&o.stdout).lines().any(|l| {
        let f: Vec<&str> = l.trim_end_matches(';').split(':').collect();
        f.len() >= 5
            && f[f.len() - 1] == "free"
            && f[3].trim_end_matches('B').parse::<i64>().is_ok_and(|n| n > 0)
    })
}

fn uefi(ov: &str) -> bool {
    if ov != "auto" {
        return ov == "yes";
    }
    std::path::Path::new("/sys/firmware/efi").is_dir()
}

fn boot_disk(devs: &[Dev]) -> String {
    let Ok(o) = Command::new("findmnt").args(["-no", "SOURCE", "/run/archiso/bootmnt"]).output() else {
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
    if want.is_empty() { String::new() } else { find(devs, "", &want).unwrap_or_default() }
}

// ---------------------------------------------------------------- terminal

/// ratatui over crossterm, drawing to /dev/tty (as gum does) so `r=$(prog)` gets only the answer.
/// crossterm takes raw mode and keys from stdin (or /dev/tty when stdin is not a terminal) and
/// the size from a TIOCGWINSZ ioctl; nothing here sends a terminal query (no OSC 11, no DA1).
type Term = Terminal<CrosstermBackend<File>>;

static TTY_FD: AtomicI32 = AtomicI32::new(-1);
static mut SAVED: Option<libc::termios> = None;
const LEAVE_UI: &str = "\x1b[?25h\x1b[?1049l";

fn open_term() -> std::io::Result<Term> {
    let mut f = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
    let fd = f.as_raw_fd();
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) == 0 {
            SAVED = Some(t);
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
        #[allow(static_mut_refs)]
        if let Some(t) = SAVED.as_ref() {
            libc::tcsetattr(fd, libc::TCSAFLUSH, t);
        }
    }
}

extern "C" fn on_signal(sig: libc::c_int) {
    restore(TTY_FD.load(Ordering::SeqCst)); // write(2) and tcsetattr(3) are async-signal-safe
    unsafe { libc::_exit(128 + sig) };
}

#[derive(Debug, PartialEq)]
enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Enter,
    Esc,
    CtrlC,
    Yes,
    No,
    Toggle,
}

fn key_of(e: &KeyEvent) -> Option<Key> {
    if e.kind != KeyEventKind::Press {
        return None;
    }
    if e.modifiers.contains(KeyModifiers::CONTROL) {
        return matches!(e.code, KeyCode::Char('c')).then_some(Key::CtrlC);
    }
    Some(match e.code {
        KeyCode::Up | KeyCode::Char('k') => Key::Up,
        KeyCode::Down | KeyCode::Char('j') => Key::Down,
        KeyCode::Left | KeyCode::Char('h') => Key::Left,
        KeyCode::Right | KeyCode::Char('l') => Key::Right,
        KeyCode::Home | KeyCode::Char('g') => Key::Home,
        KeyCode::End | KeyCode::Char('G') => Key::End,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Toggle,
        KeyCode::Char('y' | 'Y') => Key::Yes,
        KeyCode::Char('n' | 'N') => Key::No,
        _ => return None,
    })
}

// ---------------------------------------------------------------- screens

#[derive(Clone, Copy, PartialEq)]
enum Scr {
    Disk,
    Mode,
    Confirm,
}

enum Widget {
    Select { title: String, opts: Vec<(String, String)>, cur: usize },
    Confirm { title: String, yes: String, no: String, val: bool },
}

struct Wizard {
    t: Catalog,
    logo: Vec<String>,
    logo_w: usize,
    uefi: String,
    free: String,
    disks: Vec<Dev>,
    only: bool,
    scr: Scr,
    intro: String,
    notes: Vec<String>,
    w: Widget,
    disk: String,
    mode: String,
    mode_ask: bool,
    done: Option<Result<String, i32>>, // Ok(install_target) | Err(exit code)
}

/// Flex::Center, but an odd leftover column goes right (lipgloss/gum rounding, so screens match
/// the bash configurator's column for column). `spacing` sits between and after the items.
fn center(area: Rect, items: &[Constraint], spacing: u16) -> Vec<Rect> {
    let used: u16 = items
        .iter()
        .map(|c| if let Constraint::Length(n) = c { *n + spacing } else { 0 })
        .sum();
    let odd = area.width.saturating_sub(used) % 2;
    let mut cs = items.to_vec();
    cs.push(Constraint::Length(spacing)); // the last item's margin
    let r = Layout::horizontal(cs)
        .spacing(spacing)
        .flex(Flex::Center)
        .split(Rect { width: area.width - odd, ..area });
    r[..items.len()].to_vec()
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
        if UnicodeWidthStr::width(out.as_str()) + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) + 1 > w {
            break;
        }
        out.push(c);
    }
    out + "…"
}

impl Wizard {
    fn select(&mut self, title: String, opts: Vec<(String, String)>, value: &str) {
        let cur = opts.iter().position(|o| o.1 == value).unwrap_or(0);
        self.w = Widget::Select { title, opts, cur };
    }

    /// disk_form: skipped (only_disk) with one candidate.
    fn to_disk(&mut self) {
        if self.disks.len() == 1 {
            self.disk = self.disks[0].name.clone();
            self.only = true;
            return self.to_mode_or_confirm();
        }
        self.scr = Scr::Disk;
        self.intro = self.t.t("disk.intro", &[]);
        self.notes.clear();
        let opts = self.disks.iter().map(|d| (disk_info(d), d.name.clone())).collect();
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
        self.intro = self.t.t("mode.intro", &[]);
        self.notes.clear();
        let title = self.t.t("mode.header", &[&self.disk]);
        self.select(title, opts, "full_disk");
    }

    fn to_confirm(&mut self) {
        let d = self.disks.iter().find(|d| d.name == self.disk).cloned().unwrap_or_default();
        self.scr = Scr::Confirm;
        self.intro.clear();
        self.notes = vec![self.t.t("overwrite.warning", &[])];
        self.w = Widget::Confirm {
            title: self.t.t("overwrite.prompt", &[&disk_info(&d)]),
            yes: self.t.t("install.yes", &[]),
            no: self.t.t("common.change", &[]),
            val: true,
        };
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
            Scr::Confirm => {
                if let Widget::Confirm { val, .. } = &mut self.w {
                    *val = false;
                }
                self.next()
            }
        }
    }

    fn value(&self) -> (String, bool) {
        match &self.w {
            Widget::Select { opts, cur, .. } => (opts[*cur].1.clone(), false),
            Widget::Confirm { val, .. } => (String::new(), *val),
        }
    }

    fn next(&mut self) {
        let (v, yes) = self.value();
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

    fn key(&mut self, k: Key) {
        match k {
            Key::CtrlC => return self.done = Some(Err(130)),
            Key::Esc => return self.back(),
            Key::Enter => return self.next(),
            _ => {}
        }
        match &mut self.w {
            Widget::Select { opts, cur, .. } => match k {
                Key::Up => *cur = cur.saturating_sub(1),
                Key::Down => *cur = (*cur + 1).min(opts.len() - 1),
                Key::Home => *cur = 0,
                Key::End => *cur = opts.len() - 1,
                _ => {}
            },
            Widget::Confirm { val, .. } => match k {
                Key::Left | Key::Right | Key::Toggle => *val = !*val,
                Key::Yes => {
                    *val = true;
                    self.next()
                }
                Key::No => {
                    *val = false;
                    self.next()
                }
                _ => {}
            },
        }
    }

    /// The configurator's screen as ratatui layouts. Horizontally: a column that starts where the
    /// centred logo starts and runs to the right edge (draw_screen's left padding). Vertically:
    /// blank, logo, blank, intro, notes, widget, each a fixed-height row.
    fn draw(&self, fr: &mut Frame) {
        let area = fr.area();
        let logo_box = center(area, &[Constraint::Length(self.logo_w as u16)], 0)[0];
        let [_, col] = Layout::horizontal([Constraint::Length(logo_box.x - area.x), Constraint::Fill(1)])
            .areas(area);
        let fw = (col.width as usize).max(10);

        let intro: Vec<Line> = if self.intro.is_empty() { vec![] } else { vec![Line::raw(self.intro.clone())] };
        let notes: Vec<Vec<Line>> =
            self.notes.iter().map(|n| wrap(n, fw).into_iter().map(Line::raw).collect()).collect();
        let gap = |v: &[Line]| if v.is_empty() { 0 } else { v.len() as u16 + 1 };

        let mut rows = vec![
            Constraint::Length(1),
            Constraint::Length(self.logo.len() as u16),
            Constraint::Length(1),
            Constraint::Length(gap(&intro)),
        ];
        rows.extend(notes.iter().map(|n| Constraint::Length(gap(n))));
        rows.push(Constraint::Fill(1));
        let r = Layout::vertical(rows).split(col);

        let green = Style::new().fg(Color::Green);
        fr.render_widget(Paragraph::new(self.logo.iter().map(|s| Line::styled(s.clone(), green)).collect::<Vec<_>>()), r[1]);
        fr.render_widget(Paragraph::new(intro), r[3]);
        for (i, n) in notes.into_iter().enumerate() {
            fr.render_widget(Paragraph::new(n), r[4 + i]);
        }
        let body = r[r.len() - 1];

        match &self.w {
            // gum choose's look: header 99, cursor and selected item 212
            Widget::Select { title, opts, cur } => {
                let head: Vec<Line> = wrap(title, fw)
                    .into_iter()
                    .map(|t| Line::styled(t, Style::new().fg(Color::Indexed(99))))
                    .collect();
                let [h, list] =
                    Layout::vertical([Constraint::Length(head.len() as u16), Constraint::Fill(1)]).areas(body);
                fr.render_widget(Paragraph::new(head), h);
                let items: Vec<ListItem> =
                    opts.iter().map(|(label, _)| ListItem::new(truncate(label, fw.saturating_sub(2)))).collect();
                let list_w = List::new(items)
                    .highlight_symbol("> ")
                    .highlight_spacing(HighlightSpacing::Always)
                    .highlight_style(Style::new().fg(Color::Indexed(212)));
                fr.render_stateful_widget(list_w, list, &mut ListState::default().with_selected(Some(*cur)));
            }
            // GUM_CONFIRM_*: prompt 6, selected 0 on 2, unselected 7 on 0, padding 0 3, margin 1;
            // the button row centred under the prompt, as gum/huh do
            Widget::Confirm { title, yes, no, val } => {
                let tl = wrap(title, fw);
                let tw = tl.iter().map(|t| UnicodeWidthStr::width(t.as_str())).max().unwrap_or(0) as u16;
                let [prompt, _, buttons] = Layout::vertical([
                    Constraint::Length(tl.len() as u16),
                    Constraint::Length(1),
                    Constraint::Length(1),
                ])
                .areas(body);
                fr.render_widget(
                    Paragraph::new(tl.into_iter().map(|t| Line::styled(t, Style::new().fg(Color::Cyan))).collect::<Vec<_>>()),
                    prompt,
                );
                let bw = |s: &str| UnicodeWidthStr::width(s) as u16 + 6;
                let row = Rect { width: tw.min(buttons.width), ..buttons };
                // each button has margin-right 1; the pair is centred under the prompt
                let [y, n] = center(row, &[Constraint::Length(bw(yes)), Constraint::Length(bw(no))], 1)[..]
                else { unreachable!() };
                let st = |on: bool| {
                    if on { Style::new().fg(Color::Black).bg(Color::Green) } else { Style::new().fg(Color::Gray).bg(Color::Black) }
                };
                fr.render_widget(Paragraph::new(format!("   {yes}   ")).style(st(*val)), y);
                fr.render_widget(Paragraph::new(format!("   {no}   ")).style(st(!*val)), n);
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
    let n = |k: &str| e(k).parse::<i64>().unwrap_or_else(|_| { eprintln!("{k}: not a number"); exit(2) });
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
        "full_disk" => emit::Target::FullDisk { disk: e("disk"), size: n("disk_size") },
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
        _ => { eprintln!("emit: full_disk or free_space"); exit(2) }
    };
    let conf = emit::user_configuration(&a, &b, &t).unwrap_or_else(|e| { eprintln!("emit: {e}"); exit(1) });
    print!("User Configuration:\n{conf}\n\nUser Credentials:\n{}", emit::user_credentials(&a));
    exit(0)
}

/// Run the disk/mode/confirm screens until `wz.done` is set.
fn disk_loop(term: &mut Term, wz: &mut Wizard) {
    while wz.done.is_none() {
        // draw() re-reads the size first, so a console that grows (late KMS) gets a full repaint
        if let Err(e) = term.draw(|fr| wz.draw(fr)) {
            wz.done = Some(Err(1));
            eprintln!("draw: {e}");
            break;
        }
        match event::read() {
            Ok(Event::Key(k)) => {
                if let Some(k) = key_of(&k) {
                    wz.key(k)
                }
            }
            Ok(_) => {} // resize, focus: redraw
            Err(_) => wz.done = Some(Err(1)), // tty gone
        }
    }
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
    let t = Catalog::load(&f["i18n"], &f["lang"]);
    let logo = match std::fs::read_to_string(&f["logo"]) {
        Ok(s) => s.trim_end_matches('\n').split('\n').map(String::from).collect::<Vec<_>>(),
        Err(e) => {
            eprintln!("{}: {e}", f["logo"]);
            exit(1)
        }
    };
    let logo_w = logo.iter().map(|l| UnicodeWidthStr::width(l.as_str())).max().unwrap_or(0);
    let devs = read_disks(&f["lsblk"]).unwrap_or_else(|e| {
        eprintln!("lsblk: {e}");
        exit(1)
    });
    let exclude = if f["lsblk"].is_empty() { boot_disk(&devs) } else { String::new() };
    let disks = candidates(&devs, &exclude);
    if disks.is_empty() {
        eprintln!("{}", t.t("disk.none", &[]));
        exit(1);
    }

    let mut term = open_term().unwrap_or_else(|e| {
        eprintln!("/dev/tty: {e}");
        exit(1)
    });
    let mut wz = Wizard {
        t,
        logo,
        logo_w,
        uefi: f["uefi"].clone(),
        free: f["free"].clone(),
        disks,
        only: false,
        scr: Scr::Disk,
        intro: String::new(),
        notes: vec![],
        w: Widget::Select { title: String::new(), opts: vec![], cur: 0 },
        disk: String::new(),
        mode: String::new(),
        mode_ask: false,
        done: None,
    };
    wz.to_disk();
    disk_loop(&mut term, &mut wz);
    let _ = terminal::disable_raw_mode();
    let _ = execute!(term.backend_mut(), cursor::Show, LeaveAlternateScreen);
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
        let devs: Vec<Dev> = doc["blockdevices"].as_array().unwrap().iter().map(dev_from).collect();
        let c = candidates(&devs, "");
        assert_eq!(c.len(), 2);
        assert_eq!(disk_info(&c[0]), "/dev/sda (119.2G) - ATA SAMSUNG SSD PM830 [vfat(/boot), ext4(/)]");
        assert_eq!(disk_info(&c[1]), "/dev/sdb (29.8G) - SanDisk Ultra");
        assert!(candidates(&devs, "/dev/sdb").len() == 1);
    }

    #[test]
    fn mmc() {
        assert!(is_mmc_aux("/dev/mmcblk0boot0"));
        assert!(is_mmc_aux("/dev/mmcblk0rpmb"));
        assert!(!is_mmc_aux("/dev/mmcblk0"));
    }

    #[test]
    fn keymap() {
        let k = |c, m| key_of(&KeyEvent::new(c, m));
        assert_eq!(k(KeyCode::Char('c'), KeyModifiers::CONTROL), Some(Key::CtrlC));
        assert_eq!(k(KeyCode::Char('j'), KeyModifiers::NONE), Some(Key::Down));
        assert_eq!(k(KeyCode::Esc, KeyModifiers::NONE), Some(Key::Esc));
    }
}
