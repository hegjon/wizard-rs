//! The terminal the prompts are drawn on, and giving it back however the wizard ends.
use ratatui::crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::crossterm::{cursor, execute};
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
const LEAVE_UI: &str = "\x1b[?25h\x1b[?1049l";

/// Undoes `open`: cooked mode, cursor back, off the alternate screen.
pub fn leave(term: &mut Term) {
    let _ = terminal::disable_raw_mode();
    let _ = execute!(term.backend_mut(), cursor::Show, LeaveAlternateScreen);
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
