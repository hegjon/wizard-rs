//! The setup prompts drawn with ratatui, standing in for gum: choose, filter,
//! input, confirm, the summary table and the greeter. Text inputs see raw
//! key events, so h/j/k/l/g/G/y/n type letters there instead of moving.

use crate::i18n::Catalog;
use crate::term::{self, Term};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::prelude::Frame;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// gum's default cursor and selection colour (212). The ISO's console has no
/// GUM_* theme exports, unlike an Omarchy desktop (hypr/gum.lua).
pub const ACCENT: Color = Color::Indexed(212);
/// gum's default header colour (99).
pub const HEADER: Color = Color::Indexed(99);
/// The setup form's input prompt, `--prompt.foreground "#845DF9"`.
pub const PROMPT: Color = Color::Rgb(132, 93, 249);
/// `say --foreground 8`.
pub const DIM: Color = Color::Indexed(8);
/// gum's default placeholder and filter prompt colour (240).
pub const FAINT: Color = Color::Indexed(240);
/// gum choose's paginator on a dark background: the current page's dot and the others.
const DOT_ON: Color = Color::Rgb(151, 151, 151);
const DOT_OFF: Color = Color::Rgb(60, 60, 60);
pub const NORMAL: Color = Color::Reset;
/// `--foreground 1`: warnings
pub const RED: Color = Color::Indexed(1);

/// Why a prompt ended without an answer: gum's exit 1 (Esc) and 130 (Ctrl+C).
#[derive(Debug, PartialEq)]
pub enum Stop {
    Back,
    Sig,
}
use Stop::{Back, Sig};

pub trait Prompt {
    type Out;
    fn render(&mut self, fr: &mut Frame, a: Rect);
    /// The answer, or why there is none, once a key settles it.
    fn key(&mut self, k: &KeyEvent) -> Option<Result<Self::Out, Stop>>;
}

fn ctrl(k: &KeyEvent, c: char) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char(c)
}

/// A key that types: no Ctrl or Alt held.
fn typed(k: &KeyEvent) -> Option<char> {
    match k.code {
        KeyCode::Char(c)
            if !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            Some(c)
        }
        _ => None,
    }
}

fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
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

/// The column steps are drawn in: from the centred logo's left edge to the
/// right edge of the screen, as the configurator's PADDING_LEFT.
pub fn column(area: Rect, logo_w: usize) -> Rect {
    let x = area.width.saturating_sub(logo_w as u16) / 2;
    Rect {
        x: area.x + x,
        width: area.width - x,
        ..area
    }
}

/// draw_screen: the logo from row 1, a blank line, the step's text; returns
/// the area left for the prompt.
fn frame(fr: &mut Frame, logo: &Logo, intro: &[(String, Color)]) -> Rect {
    let col = column(fr.area(), logo.width);
    let fw = col.width.max(10) as usize;
    let mut lines: Vec<Line> = logo
        .lines
        .iter()
        .map(|l| Line::styled(l.clone(), Style::new().fg(Color::Green)))
        .collect();
    lines.push(Line::raw(""));
    for (s, c) in intro {
        for w in wrap(s, fw) {
            lines.push(Line::styled(w, Style::new().fg(*c)));
        }
    }
    // The configurator leaves a blank line between its text and the prompt.
    if intro.last().is_some_and(|(s, _)| !s.is_empty()) {
        lines.push(Line::raw(""));
    }
    let h = (lines.len() as u16).min(col.height.saturating_sub(1));
    let [_, top, rest] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(h),
        Constraint::Fill(1),
    ])
    .areas(col);
    fr.render_widget(Paragraph::new(lines), top);
    rest
}

thread_local! {
    /// The last frame drawn, so an abort can leave it on the console as gum does.
    static LAST: std::cell::RefCell<Option<(ratatui::buffer::Buffer, u16)>> = const { std::cell::RefCell::new(None) };
}

/// Keep the frame's rows above `cut`: the logo and the step's text, without
/// the prompt, which gum erases when it exits on Enter or Esc.
fn keep(b: &ratatui::buffer::Buffer, cut: u16) {
    LAST.with(|l| *l.borrow_mut() = Some((b.clone(), cut)));
}

/// Ctrl+C: gum quits with tea.Interrupt, which skips the final (empty) render,
/// so the prompt stays on screen as last drawn and the abort lines follow it.
fn keep_prompt() {
    LAST.with(|l| {
        if let Some((b, cut)) = l.borrow_mut().as_mut() {
            let a = b.area;
            let blank = |y: u16| {
                (a.left()..a.right())
                    .all(|x| b[(x, y)].symbol() == " " && b[(x, y)].bg == Color::Reset)
            };
            *cut = (a.top()..a.bottom())
                .rev()
                .find(|&y| !blank(y))
                .map_or(*cut, |y| y + 1)
                .max(*cut);
        }
    });
}

fn sgr_color(c: Color, fg: bool) -> String {
    let (base, bright) = if fg { (30, 90) } else { (40, 100) };
    let named = |n: u8| format!("{}", if n < 8 { base + n } else { bright + n - 8 });
    match c {
        Color::Reset => format!("{}", if fg { 39 } else { 49 }),
        Color::Black => named(0),
        Color::Red => named(1),
        Color::Green => named(2),
        Color::Yellow => named(3),
        Color::Blue => named(4),
        Color::Magenta => named(5),
        Color::Cyan => named(6),
        Color::Gray => named(7),
        Color::DarkGray => named(8),
        Color::LightRed => named(9),
        Color::LightGreen => named(10),
        Color::LightYellow => named(11),
        Color::LightBlue => named(12),
        Color::LightMagenta => named(13),
        Color::LightCyan => named(14),
        Color::White => named(15),
        Color::Indexed(i) => format!("{};5;{i}", if fg { 38 } else { 48 }),
        Color::Rgb(r, g, b) => format!("{};2;{r};{g};{b}", if fg { 38 } else { 48 }),
    }
}

/// The last frame as plain console output, down to its last non-blank row,
/// with `after` (lines at the steps' column) under it: what gum leaves on
/// screen when a prompt is interrupted and the configurator prints why.
pub fn last_frame_with(logo_w: usize, after: &[String]) -> String {
    let Some((b, cut)) = LAST.with(|l| l.borrow().clone()) else {
        return after
            .iter()
            .map(|l| format!("{}\n", l.trim_start()))
            .collect();
    };
    let a = b.area;
    #[allow(unused_mut)]
    let mut rows: Vec<String> = Vec::new();
    for y in a.top()..cut.min(a.bottom()) {
        let mut out = String::new();
        let mut cur = Style::new();
        let mut pending = String::new();
        let mut skip = 0;
        for x in a.left()..a.right() {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let c = &b[(x, y)];
            skip = width(c.symbol()).saturating_sub(1);
            let st = Style::new().fg(c.fg).bg(c.bg).add_modifier(c.modifier);
            if c.symbol() == " " && c.bg == Color::Reset && !c.modifier.contains(Modifier::REVERSED)
            {
                pending.push(' ');
                continue;
            }
            out.push_str(&pending);
            pending.clear();
            if st != cur {
                let mut codes = vec!["0".to_string()];
                if c.modifier.contains(Modifier::BOLD) {
                    codes.push("1".into());
                }
                if c.modifier.contains(Modifier::DIM) {
                    codes.push("2".into());
                }
                if c.modifier.contains(Modifier::REVERSED) {
                    codes.push("7".into());
                }
                if c.fg != Color::Reset {
                    codes.push(sgr_color(c.fg, true));
                }
                if c.bg != Color::Reset {
                    codes.push(sgr_color(c.bg, false));
                }
                out.push_str(&format!("\x1b[{}m", codes.join(";")));
                cur = st;
            }
            out.push_str(c.symbol());
        }
        if cur != Style::new() {
            out.push_str("\x1b[0m");
        }
        rows.push(out);
    }
    let pad = " ".repeat(column(a, logo_w).x as usize);
    let mut s = String::from("\x1b[H\x1b[2J");
    for r in rows {
        s.push_str(&r);
        s.push('\n');
    }
    for l in after {
        if l.is_empty() {
            s.push('\n');
        } else {
            s.push_str(&format!("{pad}{l}\n"));
        }
    }
    s
}

/// The logo's file (for the greeter's animation), its lines and the widest one's width.
pub struct Logo {
    pub path: String,
    pub lines: Vec<String>,
    pub width: usize,
}

/// The logo; exits when the file can't be read.
pub fn load_logo(path: &str) -> Logo {
    let lines = match std::fs::read_to_string(path) {
        Ok(s) => s
            .trim_end_matches('\n')
            .split('\n')
            .map(String::from)
            .collect::<Vec<_>>(),
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        }
    };
    let width = lines
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(0);
    Logo {
        path: path.into(),
        lines,
        width,
    }
}

/// The terminal and the logo every screen is drawn under.
pub struct Ui {
    term: Term,
    pub logo: Logo,
}

impl Ui {
    /// Takes the terminal; exits when there is none.
    pub fn open(logo: Logo) -> Ui {
        let term = term::open().unwrap_or_else(|e| {
            eprintln!("/dev/tty: {e}");
            std::process::exit(1)
        });
        Ui { term, logo }
    }

    /// Gives the terminal back.
    pub fn leave(&mut self) {
        term::leave(&mut self.term);
    }

    /// Gives the terminal back, then exits with `code`, printing `msg` (if any) to stderr.
    pub fn quit(&mut self, code: i32, msg: &str) -> ! {
        self.leave();
        if !msg.is_empty() {
            eprintln!("{msg}");
        }
        std::process::exit(code)
    }

    /// The user gave up: the configurator's abort(), its message and the retry hint
    /// at the steps' column under the screen the prompt left behind; exit 1.
    pub fn abort(&mut self, iso: &Catalog) -> ! {
        let retry = iso.t("abort.retry", &["./.automated_script.sh"]);
        let msg = last_frame_with(
            self.logo.width,
            &[iso.t("abort.default", &[]), String::new(), retry],
        );
        self.leave();
        eprint!("{msg}");
        std::process::exit(1)
    }

    /// Draw the step and run one prompt until it answers.
    pub fn run<P: Prompt>(&mut self, intro: &[(String, Color)], p: &mut P) -> Result<P::Out, Stop> {
        loop {
            let logo = &self.logo;
            let mut cut = 0;
            if self
                .term
                .draw(|fr| {
                    let a = frame(fr, logo, intro);
                    cut = a.y;
                    p.render(fr, a)
                })
                .map(|f| keep(f.buffer, cut))
                .is_err()
            {
                return Err(Sig);
            }
            use std::sync::atomic::Ordering::Relaxed;
            match event::poll(BLINK) {
                Ok(false) => {
                    CURSOR_ON.fetch_xor(true, Relaxed);
                    continue;
                }
                Ok(true) => CURSOR_ON.store(true, Relaxed),
                Err(_) => return Err(Sig),
            }
            match event::read() {
                Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => {
                    if ctrl(&k, 'c') {
                        keep_prompt();
                        return Err(Sig);
                    }
                    if let Some(r) = p.key(&k) {
                        return r;
                    }
                }
                Ok(_) => {}
                Err(_) => return Err(Sig), // the tty went away
            }
        }
    }

    /// The welcome: true when the visitor asked to just try.
    pub fn greeter(&mut self, g: &mut Greeter, ready: &str) -> Result<bool, Stop> {
        let mut marked = false;
        let mut anim: Option<std::process::Child> = None;
        let r = loop {
            let logo = &self.logo;
            let mut below = 0;
            match self.term.draw(|fr| below = g.render(fr, logo)) {
                Ok(f) => keep(f.buffer, f.area.y),
                Err(_) => break Err(Sig),
            }
            if !marked {
                // The ready marker tells the boot splash it can let go.
                if let Some(d) = std::path::Path::new(ready).parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::write(ready, "");
                marked = true;
            }
            if anim.is_none() {
                let cols = self.term.size().map_or(0, |a| a.width);
                anim = colorshift(&mut self.term, &logo.path, below, cols);
            }
            match event::read() {
                Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => {
                    if ctrl(&k, 'c') {
                        break Err(Sig);
                    }
                    if let Some(r) = g.key(&k) {
                        break r;
                    }
                }
                // Laid out again for the new size, with the animation started over on it.
                Ok(Event::Resize(..)) => stop(&mut self.term, &mut anim),
                Ok(_) => {}
                Err(_) => break Err(Sig),
            }
        };
        stop(&mut self.term, &mut anim);
        r
    }
}

/// The configurator's greeter animation: ttfx's colorshift over the logo, a
/// green base with a cyan accent drifting through, painted upward from the row
/// under the logo (0-based `below`). The same invocation as the bash greeter;
/// without ttfx the logo stays plain green.
fn colorshift(term: &mut Term, logo: &str, below: u16, cols: u16) -> Option<std::process::Child> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    // kmscon draws 256-colour codes as xterm's own colours: there the stops are 24-bit.
    let kms = crate::i18n::kmscon_on();
    let (green, bright, cyan) = if kms {
        ("9ece6a", "9ece6a", "7dcfff")
    } else {
        ("2", "10", "6")
    };
    let tty = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/tty")
        .ok()?;
    // ttfx ends its lines with a bare newline, as the bash greeter's cooked
    // output turns into a carriage return too; raw mode has that off. Ratatui
    // only moves the cursor absolutely, so it doesn't mind.
    onlcr(&tty, true);
    let b = term.backend_mut();
    write!(b, "\x1b[{};1H\x1b7", below + 1).ok()?;
    b.flush().ok()?;
    let mut c = Command::new("ttfx");
    c.arg("-i").arg(logo);
    // ttfx centres two columns right of plain centring.
    c.args([
        "--canvas-width",
        &(if cols > 2 { cols - 2 } else { cols }).to_string(),
    ]);
    c.args(["--anchor-text", "c", "--frame-rate", "60", "--reuse-canvas"]);
    if !kms {
        c.arg("--xterm-colors");
    }
    c.args([
        "colorshift",
        "--gradient-stops",
        green,
        bright,
        cyan,
        bright,
    ]);
    c.args([
        "--gradient-frames",
        "3",
        "--cycles",
        "1000",
        "--final-gradient-stops",
        green,
    ]);
    c.stdin(Stdio::null())
        .stdout(tty)
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Output processing with newline to CR-LF on the tty, or off again.
fn onlcr(tty: &std::fs::File, on: bool) {
    use std::os::fd::AsRawFd;
    let fd = tty.as_raw_fd();
    // SAFETY: a zeroed termios filled in by tcgetattr on an open fd.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) == 0 {
            if on {
                t.c_oflag |= libc::OPOST | libc::ONLCR;
            } else {
                t.c_oflag &= !libc::OPOST;
            }
            libc::tcsetattr(fd, libc::TCSANOW, &t);
        }
    }
}

/// Stop the greeter animation and leave a clean screen: ttfx killed mid-frame
/// leaves its colours on the logo and the tty's modes its own.
fn stop(term: &mut Term, anim: &mut Option<std::process::Child>) {
    use std::io::Write;
    let Some(mut c) = anim.take() else { return };
    // SIGTERM as the bash greeter's `kill`: ttfx lets go of the tty cleanly,
    // where SIGKILL can cut an escape sequence short and swallow what follows.
    // SAFETY: a plain kill(2) on our own child, not yet reaped.
    unsafe { libc::kill(c.id() as libc::pid_t, libc::SIGTERM) };
    let _ = c.wait();
    if let Ok(t) = std::fs::File::open("/dev/tty") {
        onlcr(&t, false);
    }
    // Not term.clear(): that asks crossterm for the cursor position, which
    // writes its query to stdout (the JSON channel) and waits 2s for a reply
    // that never comes, then gives up without clearing. Drawing a blank frame
    // brings ratatui's back buffer to an empty screen, and the erase below
    // takes the cells ttfx painted behind its back with it.
    let _ = term.draw(|_| {});
    let _ = write!(term.backend_mut(), "\x1b[0m\x1b[H\x1b[2J");
    let _ = term.backend_mut().flush();
}

// ---------------------------------------------------------------- greeter

pub struct Greeter {
    pub tagline: String,
    pub hint: String,
    pub try_: Option<String>,
    pub sel: usize,
}

impl Greeter {
    /// Draws the screen and returns the row under the logo.
    fn render(&self, fr: &mut Frame, logo: &Logo) -> u16 {
        let a = fr.area();
        let lh = logo.lines.len() as u16;
        // content_h = logo_h + 4 + last, centred on the screen
        let ch = lh + 4 + self.try_.is_some() as u16;
        let top = a.y + a.height.saturating_sub(ch) / 2;
        let col = column(a, logo.width);
        let lines: Vec<Line> = logo
            .lines
            .iter()
            .map(|l| Line::styled(l.clone(), Style::new().fg(Color::Green)))
            .collect();
        fr.render_widget(
            Paragraph::new(lines),
            Rect {
                y: top,
                height: lh,
                ..col
            }
            .intersection(a),
        );
        let mut row = |y: u16, s: &str, c: Color| {
            // greeter_choices: pad = (cols - width) / 2, rounding down as `column`
            // does, where ratatui's centring rounds up
            let r = column(Rect { y, height: 1, ..a }, width(s)).intersection(a);
            fr.render_widget(
                Paragraph::new(Line::styled(s.to_string(), Style::new().fg(c))),
                r,
            );
        };
        let shade = |i: usize| {
            if self.sel == i {
                NORMAL
            } else {
                Color::DarkGray
            }
        };
        row(top + lh + 1, &self.tagline, NORMAL);
        row(top + lh + 3, &self.hint, shade(0));
        if let Some(t) = &self.try_ {
            row(top + lh + 4, t, shade(1));
        }
        top + lh
    }

    fn key(&mut self, k: &KeyEvent) -> Option<Result<bool, Stop>> {
        let can_try = self.try_.is_some();
        match k.code {
            KeyCode::Enter => Some(Ok(self.sel == 1)),
            KeyCode::Char(' ') if can_try => Some(Ok(true)),
            KeyCode::Down | KeyCode::Up | KeyCode::Tab if can_try => {
                self.sel = 1 - self.sel;
                None
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- choose

/// Keep the cursor inside a window of `rows` rows.
fn scroll(off: &mut usize, cur: usize, rows: usize) {
    if cur < *off {
        *off = cur;
    } else if rows > 0 && cur >= *off + rows {
        *off = cur + 1 - rows;
    }
}

fn header_lines(h: &str, fw: usize) -> Vec<Line<'static>> {
    if h.is_empty() {
        return vec![];
    }
    wrap(h, fw)
        .into_iter()
        .map(|l| Line::styled(l, Style::new().fg(HEADER)))
        .collect()
}

fn item_line(s: &str, on: bool, fw: usize) -> Line<'static> {
    let text = truncate(s, fw.saturating_sub(2));
    if on {
        Line::from(vec![
            Span::styled("> ", Style::new().fg(ACCENT)),
            Span::styled(text, Style::new().fg(ACCENT)),
        ])
    } else {
        Line::raw(format!("  {text}"))
    }
}

/// Up and Down move through `n` items. `gum` wraps at the ends and adds paging and Ctrl+N/P;
/// without it the cursor stops at the ends (the disk screens' huh select).
fn step(cur: &mut usize, n: usize, k: &KeyEvent, letters: bool, gum: bool) -> bool {
    if n == 0 {
        return false;
    }
    let c = |ch| letters && typed(k) == Some(ch);
    let up = |cur: &mut usize| {
        *cur = if gum {
            (*cur + n - 1) % n
        } else {
            cur.saturating_sub(1)
        }
    };
    let down = |cur: &mut usize| {
        *cur = if gum {
            (*cur + 1) % n
        } else {
            (*cur + 1).min(n - 1)
        }
    };
    match k.code {
        KeyCode::Up => up(cur),
        KeyCode::Down => down(cur),
        KeyCode::Home => *cur = 0,
        KeyCode::End => *cur = n - 1,
        KeyCode::PageUp if gum => *cur = cur.saturating_sub(10),
        KeyCode::PageDown if gum => *cur = (*cur + 10).min(n - 1),
        _ if c('k') || gum && ctrl(k, 'p') => up(cur),
        _ if c('j') || gum && ctrl(k, 'n') => down(cur),
        _ if c('g') => *cur = 0,
        _ if c('G') => *cur = n - 1,
        _ => return false,
    }
    true
}

pub struct Choose {
    pub header: String,
    pub items: Vec<String>,
    pub cur: usize,
    pub rows: usize,
    /// gum's keys (see `step`); off for the disk screens.
    pub gum: bool,
    off: usize,
}

impl Choose {
    pub fn new(header: String, items: Vec<String>, cur: usize, rows: usize) -> Choose {
        let cur = cur.min(items.len().saturating_sub(1));
        Choose {
            header,
            items,
            cur,
            rows,
            gum: true,
            off: 0,
        }
    }
}

impl Prompt for Choose {
    type Out = usize;

    fn render(&mut self, fr: &mut Frame, a: Rect) {
        let fw = a.width.max(10) as usize;
        let mut lines = header_lines(&self.header, fw);
        let rows = self
            .rows
            .min((a.height as usize).saturating_sub(lines.len()).max(1));
        if self.gum {
            // gum choose pages instead of scrolling: the page holding the cursor.
            self.off = self.cur / rows * rows;
        } else {
            scroll(&mut self.off, self.cur, rows);
        }
        let shown = self.items.len().saturating_sub(self.off).min(rows);
        for (i, s) in self.items.iter().enumerate().skip(self.off).take(rows) {
            lines.push(item_line(s, i == self.cur, fw));
        }
        let pages = self.items.len().div_ceil(rows.max(1));
        if self.gum && pages > 1 {
            // A blank row past a full page, then the paginator's dots.
            lines.extend((0..rows - shown + 1).map(|_| Line::raw("")));
            let mut dots = vec![Span::raw("  ")];
            for p in 0..pages {
                let c = if p == self.cur / rows {
                    DOT_ON
                } else {
                    DOT_OFF
                };
                dots.push(Span::styled("•", Style::new().fg(c)));
            }
            lines.push(Line::from(dots));
        }
        fr.render_widget(Paragraph::new(lines), a);
    }

    fn key(&mut self, k: &KeyEvent) -> Option<Result<usize, Stop>> {
        match k.code {
            KeyCode::Enter if !self.items.is_empty() => Some(Ok(self.cur)),
            KeyCode::Esc => Some(Err(Back)),
            _ => {
                step(&mut self.cur, self.items.len(), k, true, self.gum);
                None
            }
        }
    }
}

// ---------------------------------------------------------------- filter

/// gum filter's matching, simplified: substring hits first (earlier is
/// better), then in-order subsequence hits (tighter is better).
pub fn score(item: &str, q: &str) -> Option<i64> {
    if q.is_empty() {
        return Some(0);
    }
    let (it, q) = (item.to_lowercase(), q.to_lowercase());
    if let Some(p) = it.find(&q) {
        return Some(1_000_000 - p as i64);
    }
    let mut qs = q.chars().peekable();
    let (mut first, mut last) = (None, 0usize);
    for (i, c) in it.chars().enumerate() {
        if qs.peek() == Some(&c) {
            qs.next();
            first.get_or_insert(i);
            last = i;
        }
    }
    if qs.peek().is_some() {
        return None;
    }
    Some(-((last - first.unwrap_or(0)) as i64))
}

pub fn filter_order(items: &[String], q: &str) -> Vec<usize> {
    let mut hits: Vec<(i64, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, s)| score(s, q).map(|sc| (sc, i)))
        .collect();
    hits.sort_by_key(|&(sc, _)| std::cmp::Reverse(sc)); // stable: ties keep list order
    hits.into_iter().map(|(_, i)| i).collect()
}

pub struct Filter {
    pub header: String,
    pub placeholder: String,
    pub items: Vec<String>,
    pub rows: usize,
    query: String,
    hits: Vec<usize>,
    cur: usize,
    off: usize,
}

impl Filter {
    pub fn new(header: String, placeholder: String, items: Vec<String>, rows: usize) -> Filter {
        let hits = (0..items.len()).collect();
        Filter {
            header,
            placeholder,
            items,
            rows,
            query: String::new(),
            hits,
            cur: 0,
            off: 0,
        }
    }

    fn refilter(&mut self) {
        self.hits = filter_order(&self.items, &self.query);
        self.cur = 0;
        self.off = 0;
    }
}

fn cursor_cell(s: &str, off: Style) -> Span<'static> {
    cursor_in(s, Color::Gray, off)
}

/// The text input's block cursor: reversed, over gum's cursor foreground.
/// Whether a blinking cursor is in its shown half: bubbles' textinput blinks
/// every 530ms, and shows the cursor again on every key.
static CURSOR_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
const BLINK: std::time::Duration = std::time::Duration::from_millis(530);

/// The cursor cell: reversed in `fg` while shown, `off` (the cell's own style:
/// placeholder or plain text) in the hidden half of the blink.
fn cursor_in(s: &str, fg: Color, off: Style) -> Span<'static> {
    if CURSOR_ON.load(std::sync::atomic::Ordering::Relaxed) {
        Span::styled(
            s.to_string(),
            Style::new().fg(fg).add_modifier(Modifier::REVERSED),
        )
    } else {
        Span::styled(s.to_string(), off)
    }
}

impl Prompt for Filter {
    type Out = usize;

    fn render(&mut self, fr: &mut Frame, a: Rect) {
        let fw = a.width.max(10) as usize;
        let mut lines = header_lines(&self.header, fw);
        let mut input = vec![Span::styled("> ", Style::new().fg(FAINT))];
        if self.query.is_empty() {
            let mut ph = self.placeholder.chars();
            let first = ph.next().map(String::from).unwrap_or_else(|| " ".into());
            input.push(cursor_cell(&first, Style::new().fg(FAINT)));
            input.push(Span::styled(ph.collect::<String>(), Style::new().fg(FAINT)));
        } else {
            input.push(Span::raw(self.query.clone()));
            input.push(cursor_cell(" ", Style::new()));
        }
        lines.push(Line::from(input));
        // gum filter --height N shows N-1 matches under the header.
        let rows = self
            .rows
            .saturating_sub(1)
            .min((a.height as usize).saturating_sub(lines.len()))
            .max(1);
        scroll(&mut self.off, self.cur, rows);
        for (n, &i) in self.hits.iter().enumerate().skip(self.off).take(rows) {
            let s = truncate(&self.items[i], fw.saturating_sub(2));
            lines.push(if n == self.cur {
                Line::from(vec![
                    Span::styled("•", Style::new().fg(ACCENT)),
                    Span::raw(format!(" {s}")),
                ])
            } else {
                Line::raw(format!("  {s}"))
            });
        }
        fr.render_widget(Paragraph::new(lines), a);
    }

    fn key(&mut self, k: &KeyEvent) -> Option<Result<usize, Stop>> {
        if let Some(c) = typed(k) {
            self.query.push(c);
            self.refilter();
            return None;
        }
        match k.code {
            KeyCode::Enter => return self.hits.get(self.cur).map(|&i| Ok(i)),
            KeyCode::Esc => return Some(Err(Back)),
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter();
            }
            _ if ctrl(k, 'u') || ctrl(k, 'w') => {
                self.query.clear();
                self.refilter();
            }
            _ => {
                // gum filter's Ctrl+K and Ctrl+J are Up and Down
                let k = if ctrl(k, 'k') {
                    KeyCode::Up.into()
                } else if ctrl(k, 'j') {
                    KeyCode::Down.into()
                } else {
                    *k
                };
                step(&mut self.cur, self.hits.len(), &k, false, true);
            }
        }
        None
    }
}

// ---------------------------------------------------------------- input

pub struct Input {
    pub prompt: String,
    pub placeholder: String,
    pub password: bool,
    pub notice: Option<String>,
    value: Vec<char>,
    pos: usize,
}

impl Input {
    pub fn new(prompt: String, placeholder: String, password: bool) -> Input {
        Input {
            prompt,
            placeholder,
            password,
            notice: None,
            value: vec![],
            pos: 0,
        }
    }

    pub fn value(&self) -> String {
        self.value.iter().collect()
    }
}

impl Prompt for Input {
    type Out = String;

    fn render(&mut self, fr: &mut Frame, a: Rect) {
        let mut spans = vec![Span::styled(self.prompt.clone(), Style::new().fg(PROMPT))];
        if self.value.is_empty() {
            let mut ph = self.placeholder.chars();
            let first = ph.next().map(String::from).unwrap_or_else(|| " ".into());
            spans.push(cursor_in(&first, ACCENT, Style::new().fg(FAINT)));
            spans.push(Span::styled(ph.collect::<String>(), Style::new().fg(FAINT)));
        } else {
            let shown: Vec<char> = if self.password {
                vec!['*'; self.value.len()]
            } else {
                self.value.clone()
            };
            spans.push(Span::raw(shown[..self.pos].iter().collect::<String>()));
            let at = shown
                .get(self.pos)
                .map(|c| c.to_string())
                .unwrap_or_else(|| " ".into());
            spans.push(cursor_in(&at, ACCENT, Style::new()));
            if self.pos + 1 < shown.len() {
                spans.push(Span::raw(shown[self.pos + 1..].iter().collect::<String>()));
            }
        }
        let mut lines = vec![Line::from(spans)];
        if let Some(n) = &self.notice {
            lines.push(Line::raw(""));
            for l in wrap(n, a.width.max(10) as usize) {
                lines.push(Line::styled(l, Style::new().fg(Color::Red)));
            }
        }
        fr.render_widget(Paragraph::new(lines), a);
    }

    fn key(&mut self, k: &KeyEvent) -> Option<Result<String, Stop>> {
        if let Some(c) = typed(k) {
            self.value.insert(self.pos, c);
            self.pos += 1;
            self.notice = None;
            return None;
        }
        match k.code {
            KeyCode::Enter => return Some(Ok(self.value())),
            KeyCode::Esc => return Some(Err(Back)),
            KeyCode::Backspace if self.pos > 0 => {
                self.pos -= 1;
                self.value.remove(self.pos);
            }
            KeyCode::Delete if self.pos < self.value.len() => {
                self.value.remove(self.pos);
            }
            KeyCode::Left => self.pos = self.pos.saturating_sub(1),
            KeyCode::Right => self.pos = (self.pos + 1).min(self.value.len()),
            KeyCode::Home => self.pos = 0,
            KeyCode::End => self.pos = self.value.len(),
            _ if ctrl(k, 'a') => self.pos = 0,
            _ if ctrl(k, 'e') => self.pos = self.value.len(),
            _ if ctrl(k, 'u') => {
                self.value.drain(..self.pos);
                self.pos = 0;
            }
            _ if ctrl(k, 'k') => self.value.truncate(self.pos),
            _ => {}
        }
        None
    }
}

// ---------------------------------------------------------------- confirm

/// gum table -s TAB -p: a rounded table in faint borders, a space either side of each cell,
/// the first row its header and the first data row bold (gum's selected-row style).
pub fn table_lines(rows: &[(String, String)]) -> Vec<Line<'static>> {
    if rows.is_empty() {
        return vec![];
    }
    let w0 = rows.iter().map(|r| width(&r.0)).max().unwrap_or(0) + 2;
    let w1 = rows.iter().map(|r| width(&r.1)).max().unwrap_or(0) + 2;
    let border = Style::new();
    let bar = |l: &str, m: &str, r: &str| {
        Line::styled(
            format!("{l}{}{m}{}{r}", "─".repeat(w0), "─".repeat(w1)),
            border,
        )
    };
    let cell = |out: &mut Vec<Span<'static>>, s: &str, w: usize, bold: bool| {
        out.push(Span::raw(" "));
        let st = if bold {
            Style::new().add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        out.push(Span::styled(s.to_string(), st));
        out.push(Span::raw(" ".repeat(w - 1 - width(s))));
        out.push(Span::styled("│", border));
    };
    let mut out = vec![bar("╭", "┬", "╮")];
    for (i, (a, b)) in rows.iter().enumerate() {
        let mut l = vec![Span::styled("│", border)];
        cell(&mut l, a, w0, i == 1);
        cell(&mut l, b, w1, i == 1);
        out.push(Line::from(l));
        if i == 0 {
            out.push(bar("├", "┼", "┤"));
        }
    }
    out.push(bar("╰", "┴", "╯"));
    out
}

pub struct Confirm {
    pub prompt: String,
    pub yes: String,
    pub no: String,
    pub val: bool,
    pub table: Vec<Line<'static>>,
    /// The buttons centred under the prompt (gum, the disk overwrite confirm) rather than from
    /// the left edge (the setup form's confirms).
    pub center: bool,
}

impl Confirm {
    pub fn new(prompt: String, yes: String, no: String) -> Confirm {
        Confirm {
            prompt,
            yes,
            no,
            val: true,
            table: vec![],
            center: false,
        }
    }
}

/// Flex::Center, but an odd leftover column goes right (lipgloss/gum rounding, so screens match
/// the bash configurator's column for column). `spacing` sits between and after the items.
fn center(area: Rect, items: &[Constraint], spacing: u16) -> Vec<Rect> {
    let used: u16 = items
        .iter()
        .map(|c| {
            if let Constraint::Length(n) = c {
                *n + spacing
            } else {
                0
            }
        })
        .sum();
    let odd = area.width.saturating_sub(used) % 2;
    let mut cs = items.to_vec();
    cs.push(Constraint::Length(spacing)); // the last item's margin
    let r = Layout::horizontal(cs)
        .spacing(spacing)
        .flex(Flex::Center)
        .split(Rect {
            width: area.width - odd,
            ..area
        });
    r[..items.len()].to_vec()
}

impl Prompt for Confirm {
    type Out = bool;

    /// gum confirm: the prompt, a blank line and the buttons.
    fn render(&mut self, fr: &mut Frame, a: Rect) {
        let fw = a.width.max(10) as usize;
        let mut lines: Vec<Line> = self.table.clone();
        // gum confirm draws one column in from its padding, the table does not
        let ind = |l: Line<'static>| {
            let mut sp = vec![Span::raw(" ")];
            sp.extend(l.spans);
            Line::from(sp)
        };
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        let prompt = wrap(&self.prompt, fw.saturating_sub(1));
        let tw = prompt.iter().map(|l| width(l)).max().unwrap_or(0) as u16;
        // GUM_CONFIRM_*: prompt 6, selected 0 on 2, unselected 7 on 0, padding 0 3, margin 1
        lines.extend(prompt.into_iter().map(|l| {
            ind(Line::from(Span::styled(
                l,
                Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            )))
        }));
        let bw = |s: &str| width(s) as u16 + 6;
        let (yw, nw) = (bw(&self.yes), bw(&self.no));
        let r = if self.center {
            // short of rows, the prompt gives way rather than the buttons; margin-right 1 on
            // each button and the pair centred under the prompt
            let [text, _, row] = Layout::vertical([
                Constraint::Length(lines.len() as u16),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .areas(a);
            fr.render_widget(Paragraph::new(lines), text);
            center(
                Rect {
                    x: row.x + 1,
                    width: tw.min(row.width.saturating_sub(1)),
                    ..row
                },
                &[Constraint::Length(yw), Constraint::Length(nw)],
                1,
            )
        } else {
            // one block from the top: short of rows, the buttons are clipped first
            let y = a.y + lines.len() as u16 + 1;
            fr.render_widget(Paragraph::new(lines), a);
            if y >= a.bottom() {
                return;
            }
            let row = Rect {
                x: a.x + 1,
                y,
                height: 1,
                width: a.width.saturating_sub(1),
            };
            Layout::horizontal([Constraint::Length(yw), Constraint::Length(nw)])
                .spacing(2)
                .split(row)
                .to_vec()
        };
        let st = |on: bool| {
            if on {
                Style::new().fg(Color::Black).bg(Color::Green)
            } else {
                Style::new().fg(Color::Gray).bg(Color::Black)
            }
        };
        fr.render_widget(
            Paragraph::new(format!("   {}   ", self.yes)).style(st(self.val)),
            r[0],
        );
        fr.render_widget(
            Paragraph::new(format!("   {}   ", self.no)).style(st(!self.val)),
            r[1],
        );
    }

    fn key(&mut self, k: &KeyEvent) -> Option<Result<bool, Stop>> {
        match (k.code, typed(k)) {
            (KeyCode::Enter, _) => Some(Ok(self.val)),
            (KeyCode::Esc, _) => Some(Ok(false)),
            (_, Some('y' | 'Y')) => Some(Ok(true)),
            (_, Some('n' | 'N')) => Some(Ok(false)),
            (KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab, _)
            | (_, Some('h' | 'l')) => {
                self.val = !self.val;
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    #[test]
    fn filter_ranks_substrings_first() {
        let items: Vec<String> = ["Europe/Oslo", "Europe/London", "America/Los_Angeles"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(filter_order(&items, "los"), vec![2]); // "oslo" has no l..o..s
        assert_eq!(filter_order(&items, "eol"), vec![1, 0, 2]); // subsequences, tightest span first
        assert_eq!(filter_order(&items, ""), vec![0, 1, 2]);
        assert_eq!(filter_order(&items, "lon"), vec![1, 2]); // London, then L-o-s_A-n-geles
        assert_eq!(filter_order(&items, "zz"), Vec::<usize>::new());
    }

    #[test]
    fn text_input_keeps_letters() {
        let mut i = Input::new("Username> ".into(), String::new(), false);
        for c in "jkhlgGyn".chars() {
            assert_eq!(i.key(&press(KeyCode::Char(c))), None);
        }
        assert_eq!(i.key(&press(KeyCode::Backspace)), None);
        assert_eq!(i.key(&press(KeyCode::Enter)), Some(Ok("jkhlgGy".into())));
        assert_eq!(i.key(&press(KeyCode::Esc)), Some(Err(Back)));
    }

    #[test]
    fn filter_types_letters() {
        let items: Vec<String> = ["Norsk", "English"].iter().map(|s| s.to_string()).collect();
        let mut f = Filter::new(String::new(), String::new(), items, 10);
        f.key(&press(KeyCode::Char('j'))); // no hits; j types, does not move
        assert_eq!(f.key(&press(KeyCode::Backspace)), None);
        f.key(&press(KeyCode::Char('g')));
        assert_eq!(f.key(&press(KeyCode::Enter)), Some(Ok(1)));
    }

    #[test]
    fn confirm_keys() {
        let mut c = Confirm::new("?".into(), "Yes".into(), "No".into());
        assert_eq!(c.key(&press(KeyCode::Right)), None);
        assert_eq!(c.key(&press(KeyCode::Enter)), Some(Ok(false)));
        assert_eq!(c.key(&press(KeyCode::Char('y'))), Some(Ok(true)));
        assert_eq!(c.key(&press(KeyCode::Esc)), Some(Ok(false)));
    }

    #[test]
    fn choose_keys_gum_or_not() {
        let mut c = Choose::new("?".into(), vec!["a".into(), "b".into()], 0, 5);
        c.key(&press(KeyCode::Up));
        assert_eq!(c.cur, 1);
        c.gum = false;
        c.key(&press(KeyCode::Char('j')));
        assert_eq!(c.cur, 1);
        c.key(&press(KeyCode::PageUp));
        c.key(&KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        assert_eq!(c.cur, 1);
        c.key(&press(KeyCode::Char('k')));
        c.key(&press(KeyCode::Up));
        assert_eq!(c.cur, 0);
        assert_eq!(c.key(&press(KeyCode::Esc)), Some(Err(Back)));
    }

    #[test]
    fn table() {
        let t = table_lines(&[
            ("Field".into(), "Value".into()),
            ("User".into(), "jonny".into()),
        ]);
        let txt = |l: &Line| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        assert_eq!(txt(&t[0]), "╭───────┬───────╮");
        assert_eq!(txt(&t[3]), "│ User  │ jonny │");
        assert_eq!(t.len(), 5);
    }
}
