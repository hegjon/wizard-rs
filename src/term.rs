//! The terminal the prompts are drawn on, and giving it back however the wizard ends.
//!
//! The screens are drawn on the main screen, from a cleared one, as the configurator's
//! draw_screen and gum do; not on the alternate screen, which would take the last screen away
//! with it. What the wizard leaves on screen stays there, and what is printed next follows it.
use ratatui::crossterm::cursor::{Hide, MoveTo, Show};
use ratatui::crossterm::execute;
use ratatui::crossterm::style::Print;
use ratatui::crossterm::terminal::{self, Clear, ClearType};
use ratatui::prelude::{CrosstermBackend, Terminal};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::OnceLock;

/// ratatui over crossterm, drawing to /dev/tty (as gum does) so `r=$(prog)` gets only the answer.
/// crossterm takes raw mode and keys from stdin (or /dev/tty when stdin is not a terminal) and
/// the size from a TIOCGWINSZ ioctl; nothing here sends a terminal query (no OSC 11, no DA1).
pub type Term = Terminal<CrosstermBackend<File>>;

pub static TTY_FD: AtomicI32 = AtomicI32::new(-1);
static SAVED: OnceLock<libc::termios> = OnceLock::new();
/// For a wizard that is killed or panics: the cursor back, under the screen.
const GIVE_BACK: &str = "\x1b[?25h\x1b[999;1H\n";

/// Undoes `open`: cooked mode and the cursor back, at the start of `row` with the screen
/// erased from there down. A screen that is full to the last row scrolls up a line instead.
pub fn leave(term: &mut Term, row: u16) {
    let _ = terminal::disable_raw_mode();
    let rows = term.size().map_or(u16::MAX, |s| s.height);
    let tty = term.backend_mut();
    let _ = if row < rows {
        execute!(tty, MoveTo(0, row), Clear(ClearType::FromCursorDown), Show)
    } else {
        execute!(tty, MoveTo(0, rows.saturating_sub(1)), Print("\n"), Show)
    };
}

pub fn open() -> std::io::Result<Term> {
    let mut f = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
    let fd = f.as_raw_fd();
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) == 0 {
            let _ = SAVED.set(t);
        }
    }
    TTY_FD.store(fd, Ordering::SeqCst);
    // a killed wizard must not leave the console raw and without a cursor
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
    execute!(f, Hide, MoveTo(0, 0), Clear(ClearType::All))?;
    Terminal::new(CrosstermBackend::new(f))
}

fn restore(fd: i32) {
    if fd < 0 {
        return;
    }
    unsafe {
        libc::write(fd, GIVE_BACK.as_ptr().cast(), GIVE_BACK.len());
        if let Some(t) = SAVED.get() {
            libc::tcsetattr(fd, libc::TCSAFLUSH, t);
        }
    }
}

extern "C" fn on_signal(sig: libc::c_int) {
    restore(TTY_FD.load(Ordering::SeqCst)); // write(2) and tcsetattr(3) are async-signal-safe
    unsafe { libc::_exit(128 + sig) };
}
