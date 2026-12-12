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
mod disk;
mod emit;
mod flow;
mod form;
mod i18n;
mod term;
mod ui;

use disk::Wizard;
use i18n::Iso;
use std::collections::HashMap;
use std::process::exit;
use ui::Ui;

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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("emit") {
        emit::main(args.get(2).map(String::as_str).unwrap_or(""));
    }
    if args.get(1).map(String::as_str) == Some("setup") {
        flow::main();
    }
    let f = flags();
    let t = Iso::read(&f["i18n"], &f["lang"]);
    let logo = ui::load_logo(&f["logo"]);
    let disks = disk::disks(&f["lsblk"], &t).unwrap_or_else(|m| {
        eprintln!("{m}");
        exit(1)
    });

    let mut term = term::open().unwrap_or_else(|e| {
        eprintln!("/dev/tty: {e}");
        exit(1)
    });
    let mut wz = Wizard::new(t, f["uefi"].clone(), f["free"].clone(), disks);
    wz.run(&mut Ui {
        term: &mut term,
        logo: &logo,
    });
    term::leave(&mut term);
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
