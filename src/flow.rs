//! `omarchy-wizard-rs setup`: the configurator's prompt flow, from the greeter through the
//! disk confirm, on one terminal with no gum.
//!
//! stdout gets the answers as shell assignments for `eval`, so bash keeps partitioning,
//! firmware, try mode and writing user_configuration.json (`omarchy-wizard-rs emit`):
//!
//!   language=… keyboard=… keyboard_label=… keyboard_input_method=… keyboard_xkb_layout=…
//!   defer_provisioning=… timezone=… username=… password=… password_hash=… hostname=…
//!   disk=… install_target=… resume_stage=…
//!
//! Exit: 0 done, 1 aborted (abort.* already printed), 75 switch to kmscon (answers so far
//! printed, resume_stage=user; rerun with them exported and resume_stage=user), 76 try mode
//! picked on the greeter.

use crate::form::{self, UserErr};
use crate::i18n::{self, Form, Iso, Locale};
use crate::ui::{self, Choose, Confirm, Filter, Greeter, Input, Ui, R};
use crate::{emit, leave, open_term, Term, Wizard};
use ratatui::style::Color;
use std::collections::HashMap;
use std::io::Write;
use std::ops::{Deref, DerefMut};
use std::process::{exit, Command, Stdio};

pub const KMSCON_SWITCH: i32 = 75;
pub const TRY: i32 = 76;

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

fn env_or(k: &str, d: &str) -> String {
    std::env::var(k)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| d.into())
}

/// bash's `printf %q`, close enough for eval: single quotes unless plainly safe.
pub fn shq(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:+@,".contains(c))
    {
        return s.into();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// omarchy_kmscon_face
pub fn kmscon_face(lang: &str) -> &'static str {
    match lang {
        "ja" => "Noto Sans Mono CJK JP",
        "ko" => "Noto Sans Mono CJK KR",
        "zh-TW" => "Noto Sans Mono CJK TC",
        _ => "Noto Sans Mono CJK SC",
    }
}

/// omarchy_keymap_xkb, from the shell library itself so the extras table stays single-sourced.
fn keymap_xkb(keymap: &str) -> String {
    let lib = [
        env("KMSCON_LIB"),
        "/usr/share/omarchy-iso/kmscon.sh".into(),
        format!(
            "{}/install/provisioning/kmscon.sh",
            env_or("OMARCHY_PATH", "/usr/share/omarchy")
        ),
    ]
    .into_iter()
    .find(|p| !p.is_empty() && std::path::Path::new(p).is_file());
    let Some(lib) = lib else {
        return "us - - -".into();
    };
    Command::new("bash")
        .args([
            "-c",
            r#"source "$1" && omarchy_keymap_xkb "$2""#,
            "_",
            &lib,
            keymap,
        ])
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "us - - -".into())
}

/// openssl passwd -6 -stdin, as setup-form.sh hashes.
fn password_hash(pw: &str) -> Option<String> {
    let mut c = Command::new("openssl")
        .args(["passwd", "-6", "-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    c.stdin.take()?.write_all(pw.as_bytes()).ok()?;
    let o = c.wait_with_output().ok()?;
    let h = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !h.is_empty()).then_some(h)
}

/// `cd $OMARCHY_ISO_SHARE && python -m orchestrator.region TZ || echo global`
fn region(share: &str, tz: &str) -> String {
    Command::new("python")
        .args(["-m", "orchestrator.region", tz])
        .current_dir(share)
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "global".into())
}

fn preset_file(path: &str) -> HashMap<String, String> {
    let Ok(b) = std::fs::read(path) else {
        return HashMap::new();
    };
    let Ok(serde_json::Value::Object(o)) = serde_json::from_slice(&b) else {
        return HashMap::new();
    };
    o.into_iter()
        .filter_map(|(k, v)| {
            v.as_str()
                .filter(|s| !s.is_empty())
                .map(|s| (k, s.to_string()))
        })
        .collect()
}

/// language-defaults.json: `{"bg":{"keyboard":"Bulgarian","timezone":"Europe/Sofia"},…}`
fn language_default(path: &str, lang: &str, field: &str) -> Option<String> {
    let b = std::fs::read(path).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&b).ok()?;
    v.get(lang)?
        .get(field)?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn is_console_tty() -> bool {
    let fd = crate::TTY_FD.load(std::sync::atomic::Ordering::Relaxed);
    let fd = if fd >= 0 { fd } else { 0 };
    let p = unsafe { libc::ttyname(fd) };
    if p.is_null() {
        return false;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(p) }
        .to_string_lossy()
        .into_owned();
    name.starts_with("/dev/tty")
}

/// The prompts' answers plus where to install and where a kmscon restart picks up.
#[derive(Default)]
struct Answers {
    a: emit::Answers,
    disk: String,
    install_target: String,
    /// the one candidate disk, picked without a list (the configurator's only_disk)
    only_disk: bool,
    resume_stage: String,
}

impl Deref for Answers {
    type Target = emit::Answers;
    fn deref(&self) -> &emit::Answers {
        &self.a
    }
}

impl DerefMut for Answers {
    fn deref_mut(&mut self) -> &mut emit::Answers {
        &mut self.a
    }
}

impl Answers {
    fn print(&self) {
        let v = [
            ("language", &self.language),
            ("keyboard", &self.keyboard),
            ("keyboard_label", &self.keyboard_label),
            ("keyboard_input_method", &self.keyboard_input_method),
            ("keyboard_xkb_layout", &self.keyboard_xkb_layout),
            ("defer_provisioning", &self.defer_provisioning.to_string()),
            ("timezone", &self.timezone),
            ("username", &self.username),
            ("password", &self.password),
            ("password_hash", &self.password_hash),
            ("hostname", &self.hostname),
            ("disk", &self.disk),
            ("install_target", &self.install_target),
            ("only_disk", &self.only_disk.to_string()),
            ("resume_stage", &self.resume_stage),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={}\n", shq(v)))
        .collect::<String>();
        print!("{v}");
    }

    fn set_layout(&mut self, l: &form::Layout) {
        self.keyboard_label = l.label.clone();
        self.keyboard = l.keymap.clone();
        self.keyboard_input_method = l.im.clone();
        self.keyboard_xkb_layout = l.xkb.clone();
    }
}

/// How a step ended, so the flow can step back.
enum Step {
    Next,
    Back,
    Abort,
}

struct Setup {
    f: HashMap<String, String>,
    share: String,
    omarchy: String,
    iso: Iso,
    form: Form,
    locales: Option<Vec<Locale>>,
    presets: HashMap<String, String>,
    defaults: String,
    layouts: Vec<form::Layout>,
    a: Answers,
    geo: Option<std::thread::JoinHandle<(Vec<String>, Option<String>)>>,
    zones: Option<(Vec<String>, Option<String>)>,
}

impl Setup {
    fn preset(&self, k: &str) -> Option<&str> {
        self.presets.get(k).map(String::as_str)
    }

    fn translated(&self) -> bool {
        Iso::translated(&self.iso.dir, &self.a.language)
    }

    fn language_label(&self) -> String {
        match &self.locales {
            Some(l) => i18n::language_label(l, &self.a.language, self.translated()),
            None => self.a.language.clone(),
        }
    }

    /// i18n_load + set_form_language
    fn load_language(&mut self) {
        self.iso = Iso::load(&self.f["i18n"], &self.a.language);
        let fl = if self.translated() {
            self.a.language.clone()
        } else {
            "en".into()
        };
        self.form = Form::load(&format!("{}/default/i18n", self.omarchy), &fl);
    }

    fn keyboard_default(&self) -> String {
        language_default(&self.defaults, &self.a.language, "keyboard")
            .unwrap_or_else(|| form::DEFAULT_KEYBOARD.into())
    }

    fn timezone_fallback(&self) -> String {
        language_default(&self.defaults, &self.a.language, "timezone")
            .unwrap_or_else(|| "UTC".into())
    }

    fn intro(&self) -> Vec<(String, Color)> {
        vec![(self.iso.t("keyboard.intro", &[]), ui::NORMAL)]
    }

    /// confirm_prepare_for_another_owner
    fn owner(&self, ui: &mut Ui) -> bool {
        let intro = vec![
            (self.iso.t("owner.title", &[]), ui::NORMAL),
            (self.iso.t("owner.detail", &[]), ui::DIM),
        ];
        let mut c = Confirm::new(
            self.iso.t("owner.prompt", &[]),
            self.iso.t("owner.yes", &[]),
            self.iso.t("owner.no", &[]),
        );
        matches!(ui.run(&intro, &mut c), R::Ok(true))
    }

    /// language_form: Esc asks again; Ctrl+C offers deferring to another owner.
    fn language_form(&mut self, ui: &mut Ui) -> Step {
        let Some(locales) = &self.locales else {
            return Step::Next;
        };
        let rows = i18n::language_rows(locales, &self.iso.dir, &self.a.language);
        let labels: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
        loop {
            let intro = vec![
                (self.iso.t("keyboard.intro", &[]), ui::NORMAL),
                (self.iso.t("keyboard.anotherOwner", &[]), ui::DIM),
            ];
            let mut p = Filter::new(
                self.iso.t("language.header", &[]),
                "Filter...".into(),
                labels.clone(),
                10,
            );
            match ui.run(&intro, &mut p) {
                R::Ok(i) => {
                    self.a.language = rows[i].1.clone();
                    self.load_language();
                    return Step::Next;
                }
                R::Sig if self.owner(ui) => {
                    self.a.defer_provisioning = true;
                    return Step::Next;
                }
                _ => {}
            }
        }
    }

    /// keyboard_form: Esc goes back to the language, Ctrl+C asks again.
    fn keyboard_form(&mut self, ui: &mut Ui) -> Step {
        let want = self.a.keyboard_label.clone();
        let want = if want.is_empty() {
            self.keyboard_default()
        } else {
            want
        };
        let cur = self
            .layouts
            .iter()
            .position(|l| l.label == want)
            .unwrap_or(0);
        let mut intro = self.intro();
        if !self.translated() && self.a.language != "en" {
            intro.push((
                format!(
                    "The installer stays in English. Omarchy will be in {} once installed.",
                    self.language_label()
                ),
                ui::DIM,
            ));
        }
        loop {
            let items = self.layouts.iter().map(|l| l.label.clone()).collect();
            let mut p = Choose::new(self.form.t("setupForm.keyboardHeader", &[]), items, cur, 10);
            match ui.run(&intro, &mut p) {
                R::Ok(i) => {
                    let l = self.layouts[i].clone();
                    self.a.set_layout(&l);
                    return Step::Next;
                }
                R::Back => return Step::Back,
                R::Sig => continue,
            }
        }
    }

    fn zones(&mut self) -> (Vec<String>, Option<String>) {
        if self.zones.is_none() {
            let z = self
                .geo
                .take()
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            self.zones = Some(z);
        }
        self.zones.clone().unwrap()
    }

    /// user_form: timezone, username, password; Esc steps back one prompt.
    fn user_form(&mut self, ui: &mut Ui) -> Step {
        let mut stage = 0;
        loop {
            match stage {
                0 => {
                    if let Some(tz) = self.preset("timezone") {
                        self.a.timezone = tz.into();
                        stage = 1;
                        continue;
                    }
                    let (zones, geo) = self.zones();
                    let guess = geo.or_else(|| Some(self.timezone_fallback()));
                    let zones = if zones.is_empty() {
                        vec!["UTC".to_string()]
                    } else {
                        zones
                    };
                    let zones = form::order_zones(zones, guess.as_deref());
                    let mut p = Filter::new(
                        self.form.t("setupForm.timezoneHeader", &[]),
                        self.form.t("setupForm.timezonePlaceholder", &[]),
                        zones.clone(),
                        10,
                    );
                    match ui.run(&self.intro(), &mut p) {
                        R::Ok(i) => {
                            self.a.timezone = zones[i].clone();
                            stage = 1
                        }
                        R::Back => return Step::Back,
                        R::Sig => return Step::Abort,
                    }
                }
                1 => {
                    let intro = self.intro();
                    let mut p = Input::new(
                        self.form.t("setupForm.usernamePrompt", &[]),
                        self.form.t("setupForm.usernamePlaceholder", &[]),
                        false,
                    );
                    loop {
                        match ui.run(&intro, &mut p) {
                            R::Ok(u) => match form::check_username(&u) {
                                Ok(()) => {
                                    self.a.username = u;
                                    stage = 2;
                                    break;
                                }
                                Err(UserErr::Invalid) => {
                                    p.notice = Some(self.form.t("setupForm.usernameInvalid", &[]))
                                }
                                Err(UserErr::Reserved) => {
                                    p.notice = Some(self.form.t("setupForm.usernameReserved", &[]))
                                }
                            },
                            R::Back if self.preset("timezone").is_some() => return Step::Back,
                            R::Back => {
                                stage = 0;
                                break;
                            }
                            R::Sig => return Step::Abort,
                        }
                    }
                }
                _ => {
                    let intro = self.intro();
                    let mut notice = None;
                    loop {
                        let mut p = Input::new(
                            self.form.t("setupForm.passwordPrompt", &[]),
                            self.form.t("setupForm.passwordPlaceholder", &[]),
                            true,
                        );
                        p.notice = notice.take();
                        let pw = match ui.run(&intro, &mut p) {
                            R::Ok(pw) => pw,
                            R::Back => {
                                stage = 1;
                                break;
                            }
                            R::Sig => return Step::Abort,
                        };
                        if pw.is_empty() {
                            notice = Some(self.form.t("setupForm.passwordBlank", &[]));
                            continue;
                        }
                        let mut c = Input::new(
                            self.form.t("setupForm.confirmPrompt", &[]),
                            self.form.t("setupForm.confirmPlaceholder", &[]),
                            true,
                        );
                        match ui.run(&intro, &mut c) {
                            R::Ok(again) if again == pw => {
                                self.a.password = pw;
                                return Step::Next;
                            }
                            R::Ok(_) => {
                                notice = Some(self.form.t("setupForm.passwordMismatch", &[]))
                            }
                            R::Back => continue,
                            R::Sig => return Step::Abort,
                        }
                    }
                }
            }
        }
    }

    /// The review table; false sends the flow back to the language.
    fn summary(&mut self, ui: &mut Ui) -> Option<bool> {
        let t = |k: &str| self.iso.t(k, &[]);
        let mut rows = vec![(t("summary.field"), t("summary.value"))];
        if self.preset("language").is_none() {
            rows.push((t("summary.language"), self.language_label()));
        }
        if self.preset("keyboard").is_none() {
            let k = if self.a.keyboard_label.is_empty() {
                &self.a.keyboard
            } else {
                &self.a.keyboard_label
            };
            rows.push((t("summary.keyboard"), k.clone()));
        }
        if self.preset("timezone").is_none() {
            rows.push((t("summary.timezone"), self.a.timezone.clone()));
        }
        let r = region(&self.share, &self.a.timezone);
        if r != "global" {
            rows.push((t("summary.region"), r));
        }
        rows.push((t("summary.username"), self.a.username.clone()));
        rows.push((
            t("summary.password"),
            "*".repeat(self.a.password.chars().count()),
        ));
        let mut c = Confirm::new(t("summary.prompt"), t("common.yes"), t("common.change"));
        c.table = ui::table_lines(&rows);
        match ui.run(&self.intro(), &mut c) {
            R::Ok(v) => Some(v),
            R::Back => Some(false),
            R::Sig => None,
        }
    }

    /// Answers so far for a kmscon restart, when the console must change keymap or font.
    fn needs_kmscon_switch(&self) -> bool {
        env("OMARCHY_KMSCON") == "1"
            && (keymap_xkb(&self.a.keyboard) != env("OMARCHY_KMSCON_XKB")
                || kmscon_face(&self.a.language) != env("OMARCHY_KMSCON_FACE"))
    }
}

/// Gives the terminal back, then exits with `code`, printing `msg` (if any) to stderr.
fn quit(term: &mut Term, code: i32, msg: &str) -> ! {
    leave(term);
    if !msg.is_empty() {
        eprintln!("{msg}");
    }
    exit(code)
}

/// The user gave up: the configurator's abort(), its message and the retry hint
/// at the steps' column under the screen the prompt left behind; exit 1.
fn abort(term: &mut Term, iso: &Iso, logo_w: usize) -> ! {
    let retry = iso.t("abort.retry", &["./.automated_script.sh"]);
    let msg = ui::last_frame_with(logo_w, &[iso.t("abort.default", &[]), String::new(), retry]);
    leave(term);
    eprint!("{msg}");
    exit(1)
}

/// The screens before the disk step; `main` walks them until the answers are complete.
#[derive(Clone, Copy)]
enum Stage {
    Greeter,
    Language,
    Keyboard,
    /// loadkeys, and the kmscon handoff (exit 75) when the language needs it
    Console,
    User,
    Summary,
    Change,
}

pub fn main() -> ! {
    let f = crate::flags();
    let share = env_or("OMARCHY_ISO_SHARE", "/usr/share/omarchy-iso");
    let omarchy = env_or("OMARCHY_PATH", "/usr/share/omarchy");
    let presets = preset_file(&env_or("PRESET_FILE", &format!("{share}/preset.json")));
    let resume = env("resume_stage");

    let (logo, logo_w) = crate::load_logo(&f["logo"]);

    // The timezone list and the geo guess run while the visitor reads the greeter.
    let geo = std::thread::spawn(|| {
        let z = if let Ok(p) = std::env::var("OMARCHY_TIMEZONES_FILE") {
            std::fs::read_to_string(p)
                .unwrap_or_default()
                .lines()
                .map(String::from)
                .collect()
        } else {
            form::zones()
        };
        let g = if std::env::var("OMARCHY_NO_GEO").is_ok() {
            None
        } else {
            form::guess_timezone(None, None)
        };
        (z, g)
    });

    let defaults = [
        format!("{share}/language-defaults.json"),
        format!("{omarchy}/install/provisioning/language-defaults.json"),
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).is_file())
    .unwrap_or_default();
    let mut s = Setup {
        iso: Iso::load(&f["i18n"], "en"),
        form: Form::load(&format!("{omarchy}/default/i18n"), "en"),
        locales: i18n::read_locales(&env_or(
            "LANGUAGES_JSON",
            &format!("{omarchy}/default/i18n/locales.json"),
        )),
        layouts: form::layouts(),
        defaults,
        presets,
        share: share.clone(),
        omarchy,
        f,
        a: Answers::default(),
        geo: Some(geo),
        zones: None,
    };
    s.a.language = s.preset("language").unwrap_or("en").to_string();
    if resume == "user" {
        let a = &mut s.a.a;
        for (k, v) in [
            ("language", &mut a.language),
            ("keyboard", &mut a.keyboard),
            ("keyboard_label", &mut a.keyboard_label),
            ("keyboard_input_method", &mut a.keyboard_input_method),
            ("keyboard_xkb_layout", &mut a.keyboard_xkb_layout),
        ] {
            if let Ok(e) = std::env::var(k) {
                *v = e;
            }
        }
        s.a.defer_provisioning = env("defer_provisioning") == "true";
    }
    s.load_language();
    if let Some(label) = s.preset("keyboard").map(str::to_string) {
        if let Some(l) = s.layouts.iter().find(|l| l.label == label).cloned() {
            s.a.set_layout(&l);
        }
    }

    let mut term = open_term().unwrap_or_else(|e| {
        eprintln!("/dev/tty: {e}");
        exit(1)
    });
    let mut ui = Ui {
        term: &mut term,
        logo: &logo,
        logo_w,
    };

    let oem = env("OMARCHY_OEM") == "1";
    let ask_language = !oem && s.preset("language").is_none() && s.locales.is_some();
    let skip_summary = ["language", "keyboard", "timezone"]
        .iter()
        .all(|k| s.preset(k).is_some());
    let mut stage = if !resume.is_empty() {
        Stage::User
    } else if !oem && env("OMARCHY_NO_GREETER") != "1" {
        Stage::Greeter
    } else {
        Stage::Language
    };
    loop {
        stage = match stage {
            Stage::Greeter => {
                let try_layer = env_or(
                    "TRY_LAYER",
                    &format!(
                        "/run/archiso/bootmnt/arch/{}/omarchy-try.sfs",
                        std::env::consts::ARCH
                    ),
                );
                let mut g = Greeter {
                    logo_path: s.f["logo"].clone(),
                    tagline: s.iso.t("greeter.tagline", &[]),
                    hint: s.iso.t("greeter.hint", &[]),
                    try_: std::path::Path::new(&try_layer)
                        .exists()
                        .then(|| s.iso.t("greeter.try", &[])),
                    sel: 0,
                };
                let ready = env_or(
                    "OMARCHY_GREETER_READY_FILE",
                    "/run/omarchy-iso/greeter-ready",
                );
                match ui.greeter(&mut g, &ready) {
                    R::Ok(false) => Stage::Language,
                    R::Ok(true) => quit(ui.term, TRY, ""),
                    _ => abort(ui.term, &s.iso, ui.logo_w),
                }
            }
            Stage::Language => {
                if ask_language {
                    s.language_form(&mut ui);
                }
                if s.a.defer_provisioning || s.preset("keyboard").is_some() {
                    Stage::Console
                } else {
                    Stage::Keyboard
                }
            }
            Stage::Keyboard => match s.keyboard_form(&mut ui) {
                Step::Back if ask_language => Stage::Language,
                Step::Next => Stage::Console,
                _ => abort(ui.term, &s.iso, ui.logo_w),
            },
            Stage::Console => {
                if !s.a.defer_provisioning && is_console_tty() {
                    let _ = Command::new("loadkeys")
                        .args(["-q", &s.a.keyboard])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                if !s.a.defer_provisioning && s.needs_kmscon_switch() {
                    leave(ui.term);
                    s.a.resume_stage = "user".into();
                    s.a.print();
                    exit(KMSCON_SWITCH)
                }
                Stage::User
            }
            Stage::User if s.a.defer_provisioning => break,
            // Back edits the keyboard; whatever it returns, the user form comes back
            Stage::User => match s.user_form(&mut ui) {
                Step::Next if skip_summary => break,
                Step::Next => Stage::Summary,
                Step::Back if s.preset("keyboard").is_none() => {
                    s.keyboard_form(&mut ui);
                    Stage::User
                }
                _ => abort(ui.term, &s.iso, ui.logo_w),
            },
            Stage::Summary => match s.summary(&mut ui) {
                Some(true) => break,
                Some(false) => Stage::Change,
                None => abort(ui.term, &s.iso, ui.logo_w),
            },
            // "change" on the summary: language, then keyboard, then the user form again
            Stage::Change => {
                if s.preset("language").is_none() && s.locales.is_some() {
                    s.language_form(&mut ui);
                }
                if !s.a.defer_provisioning && s.preset("keyboard").is_none() {
                    s.keyboard_form(&mut ui);
                }
                Stage::User
            }
        }
    }
    if s.a.defer_provisioning {
        s.a.keyboard = "us".into();
        s.a.keyboard_label.clear();
        s.a.keyboard_input_method = "none".into();
        s.a.keyboard_xkb_layout.clear();
        s.a.timezone = s.preset("timezone").unwrap_or("UTC").into();
        s.a.username.clear();
        s.a.password.clear();
        s.a.hostname = form::HOSTNAME_DEFAULT.into();
    } else {
        if s.a.timezone.is_empty() {
            s.a.timezone = "UTC".into();
        }
        s.a.password_hash = password_hash(&s.a.password)
            .unwrap_or_else(|| quit(ui.term, 1, "openssl passwd -6 failed"));
        let hw = form::hardware_name(
            &env_or("OMARCHY_DMI_DIR", "/sys/class/dmi/id"),
            &env_or("OMARCHY_DEVICE_TREE_MODEL", "/proc/device-tree/model"),
        );
        s.a.hostname = form::generate_hostname(&s.a.username, &hw);
    }

    // The disk step: the prototype's wizard, on the same terminal.
    let disks = crate::disks(&s.f["lsblk"], &s.iso).unwrap_or_else(|m| quit(ui.term, 1, &m));
    let t = s.iso.clone();
    // a deferred install always takes the whole disk
    let free = if s.a.defer_provisioning {
        "no".into()
    } else {
        s.f["free"].clone()
    };
    let mut wz = Wizard::new(t, s.f["uefi"].clone(), free, disks);
    wz.language = s.a.language.clone();
    wz.run(&mut ui);
    match wz.done.take().unwrap() {
        Ok(target) => {
            leave(ui.term);
            s.a.disk = wz.disk.clone();
            s.a.install_target = target;
            s.a.only_disk = wz.only;
            s.a.print();
            exit(0)
        }
        // disk_form, install_mode_form and confirm_install all abort on Ctrl+C
        Err(1 | 130) => abort(ui.term, &s.iso, ui.logo_w),
        Err(code) => quit(ui.term, code, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shq("Europe/Oslo"), "Europe/Oslo");
        assert_eq!(shq(""), "''");
        assert_eq!(shq("English (US)"), "'English (US)'");
        assert_eq!(shq("it's"), r"'it'\''s'");
        assert_eq!(shq("$6$salt$h"), "'$6$salt$h'");
    }

    #[test]
    fn faces() {
        assert_eq!(kmscon_face("ja"), "Noto Sans Mono CJK JP");
        assert_eq!(kmscon_face("en"), "Noto Sans Mono CJK SC");
    }
}
