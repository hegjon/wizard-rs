//! The setup prompts drawn with ratatui, standing in for gum: choose, filter,
//! input, confirm, the summary table and the greeter. Text inputs see raw
//! key events, so h/j/k/l/g/G/y/n type letters there instead of moving.

use crate::{truncate, wrap, Term};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::prelude::Frame;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// gum's cursor and selection colour.
pub const ACCENT: Color = Color::Indexed(212);
/// gum's header colour.
pub const HEADER: Color = Color::Indexed(99);
/// The setup form's input prompt, #845DF9 (99 on 256-colour consoles).
pub const PROMPT: Color = Color::Indexed(99);
/// `say --foreground 8`.
pub const DIM: Color = Color::Indexed(8);
/// Placeholders.
pub const FAINT: Color = Color::Indexed(240);
pub const NORMAL: Color = Color::Reset;
/// `--foreground 1`: warnings
pub const RED: Color = Color::Indexed(1);

/// A prompt's outcome: gum's exit 0, 1 (Esc) and 130 (Ctrl+C).
#[derive(Debug, PartialEq)]
pub enum R<T> {
    Ok(T),
    Back,
    Sig,
}

impl<T> R<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> R<U> {
        match self {
            R::Ok(v) => R::Ok(f(v)),
            R::Back => R::Back,
            R::Sig => R::Sig,
        }
    }
}

pub trait Prompt {
    type Out;
    fn render(&mut self, fr: &mut Frame, a: Rect);
    fn key(&mut self, k: &KeyEvent) -> Option<R<Self::Out>>;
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
fn frame(fr: &mut Frame, logo: &[String], logo_w: usize, intro: &[(String, Color)]) -> Rect {
    let col = column(fr.area(), logo_w);
    let fw = col.width.max(10) as usize;
    let mut lines: Vec<Line> = logo
        .iter()
        .map(|l| Line::styled(l.clone(), Style::new().fg(Color::Green)))
        .collect();
    lines.push(Line::raw(""));
    for (s, c) in intro {
        for w in wrap(s, fw) {
            lines.push(Line::styled(w, Style::new().fg(*c)));
        }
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

pub struct Ui<'a> {
    pub term: &'a mut Term,
    pub logo: &'a [String],
    pub logo_w: usize,
}

impl Ui<'_> {
    /// Draw the step and run one prompt until it answers.
    pub fn run<P: Prompt>(&mut self, intro: &[(String, Color)], p: &mut P) -> R<P::Out> {
        loop {
            let (logo, lw) = (self.logo, self.logo_w);
            if self
                .term
                .draw(|fr| {
                    let a = frame(fr, logo, lw, intro);
                    p.render(fr, a)
                })
                .is_err()
            {
                return R::Sig;
            }
            match event::read() {
                Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => {
                    if ctrl(&k, 'c') {
                        return R::Sig;
                    }
                    if let Some(r) = p.key(&k) {
                        return r;
                    }
                }
                Ok(_) => {}
                Err(_) => return R::Sig, // the tty went away
            }
        }
    }

    /// The welcome: true when the visitor asked to just try.
    pub fn greeter(&mut self, g: &mut Greeter, ready: &str) -> R<bool> {
        let mut marked = false;
        loop {
            let (logo, lw) = (self.logo, self.logo_w);
            if self.term.draw(|fr| g.render(fr, logo, lw)).is_err() {
                return R::Sig;
            }
            if !marked {
                // The ready marker tells the boot splash it can let go.
                if let Some(d) = std::path::Path::new(ready).parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::write(ready, "");
                marked = true;
            }
            match event::read() {
                Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => {
                    if ctrl(&k, 'c') {
                        return R::Sig;
                    }
                    if let Some(r) = g.key(&k) {
                        return r;
                    }
                }
                Ok(_) => {}
                Err(_) => return R::Sig,
            }
        }
    }
}

// ---------------------------------------------------------------- greeter

pub struct Greeter {
    pub tagline: String,
    pub hint: String,
    pub try_: Option<String>,
    pub sel: usize,
}

impl Greeter {
    fn render(&self, fr: &mut Frame, logo: &[String], logo_w: usize) {
        let a = fr.area();
        let lh = logo.len() as u16;
        // content_h = logo_h + 4 + last, centred on the screen
        let ch = lh + 4 + self.try_.is_some() as u16;
        let top = a.y + a.height.saturating_sub(ch) / 2;
        let col = column(a, logo_w);
        let lines: Vec<Line> = logo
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
            let r = Rect {
                x: a.x,
                y,
                width: a.width,
                height: 1,
            }
            .intersection(a);
            let p = Paragraph::new(Line::styled(s.to_string(), Style::new().fg(c)))
                .alignment(Alignment::Center);
            fr.render_widget(p, r);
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
    }

    fn key(&mut self, k: &KeyEvent) -> Option<R<bool>> {
        let can_try = self.try_.is_some();
        match k.code {
            KeyCode::Enter => Some(R::Ok(self.sel == 1)),
            KeyCode::Char(' ') if can_try => Some(R::Ok(true)),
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
        scroll(&mut self.off, self.cur, rows);
        for (i, s) in self.items.iter().enumerate().skip(self.off).take(rows) {
            lines.push(item_line(s, i == self.cur, fw));
        }
        fr.render_widget(Paragraph::new(lines), a);
    }

    fn key(&mut self, k: &KeyEvent) -> Option<R<usize>> {
        match k.code {
            KeyCode::Enter if !self.items.is_empty() => Some(R::Ok(self.cur)),
            KeyCode::Esc => Some(R::Back),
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

fn cursor_cell(s: &str) -> Span<'static> {
    Span::styled(s.to_string(), Style::new().add_modifier(Modifier::REVERSED))
}

impl Prompt for Filter {
    type Out = usize;

    fn render(&mut self, fr: &mut Frame, a: Rect) {
        let fw = a.width.max(10) as usize;
        let mut lines = header_lines(&self.header, fw);
        let mut input = vec![Span::styled("> ", Style::new().fg(ACCENT))];
        if self.query.is_empty() {
            let mut ph = self.placeholder.chars();
            let first = ph.next().map(String::from).unwrap_or_else(|| " ".into());
            input.push(cursor_cell(&first));
            input.push(Span::styled(ph.collect::<String>(), Style::new().fg(FAINT)));
        } else {
            input.push(Span::raw(self.query.clone()));
            input.push(cursor_cell(" "));
        }
        lines.push(Line::from(input));
        let rows = self
            .rows
            .min((a.height as usize).saturating_sub(lines.len()).max(1));
        scroll(&mut self.off, self.cur, rows);
        for (n, &i) in self.hits.iter().enumerate().skip(self.off).take(rows) {
            lines.push(item_line(&self.items[i], n == self.cur, fw));
        }
        fr.render_widget(Paragraph::new(lines), a);
    }

    fn key(&mut self, k: &KeyEvent) -> Option<R<usize>> {
        if let Some(c) = typed(k) {
            self.query.push(c);
            self.refilter();
            return None;
        }
        match k.code {
            KeyCode::Enter => return self.hits.get(self.cur).map(|&i| R::Ok(i)),
            KeyCode::Esc => return Some(R::Back),
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter();
            }
            _ if ctrl(k, 'u') || ctrl(k, 'w') => {
                self.query.clear();
                self.refilter();
            }
            _ => {
                let n = self.hits.len();
                if !step(&mut self.cur, n, k, false, true) {
                    if ctrl(k, 'k') {
                        step(
                            &mut self.cur,
                            n,
                            &KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
                            false,
                            true,
                        );
                    } else if ctrl(k, 'j') {
                        step(
                            &mut self.cur,
                            n,
                            &KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
                            false,
                            true,
                        );
                    }
                }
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
            spans.push(cursor_cell(&first));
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
            spans.push(cursor_cell(&at));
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

    fn key(&mut self, k: &KeyEvent) -> Option<R<String>> {
        if let Some(c) = typed(k) {
            self.value.insert(self.pos, c);
            self.pos += 1;
            self.notice = None;
            return None;
        }
        match k.code {
            KeyCode::Enter => return Some(R::Ok(self.value())),
            KeyCode::Esc => return Some(R::Back),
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

/// gum table -s TAB -p: a rounded table, the first row its header.
pub fn table_lines(rows: &[(String, String)]) -> Vec<String> {
    if rows.is_empty() {
        return vec![];
    }
    let w0 = rows.iter().map(|r| width(&r.0)).max().unwrap_or(0);
    let w1 = rows.iter().map(|r| width(&r.1)).max().unwrap_or(0);
    let pad = |s: &str, w: usize| format!("{s}{}", " ".repeat(w - width(s)));
    let bar = |l: &str, m: &str, r: &str| format!("{l}{}{m}{}{r}", "─".repeat(w0), "─".repeat(w1));
    let mut out = vec![bar("╭", "┬", "╮")];
    for (i, (a, b)) in rows.iter().enumerate() {
        out.push(format!("│{}│{}│", pad(a, w0), pad(b, w1)));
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
    pub table: Vec<String>,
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
        let mut lines: Vec<Line> = self.table.iter().map(|l| Line::raw(l.clone())).collect();
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        let prompt = wrap(&self.prompt, fw);
        let tw = prompt.iter().map(|l| width(l)).max().unwrap_or(0) as u16;
        // GUM_CONFIRM_*: prompt 6, selected 0 on 2, unselected 7 on 0, padding 0 3, margin 1
        lines.extend(
            prompt
                .into_iter()
                .map(|l| Line::styled(l, Style::new().fg(Color::Cyan))),
        );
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
                    width: tw.min(row.width),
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
            let row = Rect { y, height: 1, ..a };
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

    fn key(&mut self, k: &KeyEvent) -> Option<R<bool>> {
        match (k.code, typed(k)) {
            (KeyCode::Enter, _) => Some(R::Ok(self.val)),
            (KeyCode::Esc, _) => Some(R::Ok(false)),
            (_, Some('y' | 'Y')) => Some(R::Ok(true)),
            (_, Some('n' | 'N')) => Some(R::Ok(false)),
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
        assert_eq!(i.key(&press(KeyCode::Enter)), Some(R::Ok("jkhlgGy".into())));
        assert_eq!(i.key(&press(KeyCode::Esc)), Some(R::Back));
    }

    #[test]
    fn filter_types_letters() {
        let items: Vec<String> = ["Norsk", "English"].iter().map(|s| s.to_string()).collect();
        let mut f = Filter::new(String::new(), String::new(), items, 10);
        f.key(&press(KeyCode::Char('j'))); // no hits; j types, does not move
        assert_eq!(f.key(&press(KeyCode::Backspace)), None);
        f.key(&press(KeyCode::Char('g')));
        assert_eq!(f.key(&press(KeyCode::Enter)), Some(R::Ok(1)));
    }

    #[test]
    fn confirm_keys() {
        let mut c = Confirm::new("?".into(), "Yes".into(), "No".into());
        assert_eq!(c.key(&press(KeyCode::Right)), None);
        assert_eq!(c.key(&press(KeyCode::Enter)), Some(R::Ok(false)));
        assert_eq!(c.key(&press(KeyCode::Char('y'))), Some(R::Ok(true)));
        assert_eq!(c.key(&press(KeyCode::Esc)), Some(R::Ok(false)));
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
        assert_eq!(c.key(&press(KeyCode::Esc)), Some(R::Back));
    }

    #[test]
    fn table() {
        let t = table_lines(&[
            ("Field".into(), "Value".into()),
            ("User".into(), "jonny".into()),
        ]);
        assert_eq!(t[0], "╭─────┬─────╮");
        assert_eq!(t[3], "│User │jonny│");
        assert_eq!(t.len(), 5);
    }
}
