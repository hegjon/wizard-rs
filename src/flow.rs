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

use crate::disk;
use crate::emit;
use crate::form::{self, UserErr};
use crate::i18n::{self, read_json, Catalog, Locale};
use crate::ui::{self, Choose, Confirm, Filter, Greeter, Input, Stop, Ui};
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
    let Some(serde_json::Value::Object(o)) = read_json(path) else {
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
    read_json(path)?
        .get(lang)?
        .get(field)?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// `[[ $(tty) == /dev/tty* ]]`: standard input is a virtual console, not kmscon's pty or a
/// terminal emulator's. (The descriptor `term` opens is always named /dev/tty, so ask stdin.)
fn is_console_tty() -> bool {
    std::fs::read_link("/proc/self/fd/0").is_ok_and(|p| {
        p.to_string_lossy()
            .strip_prefix("/dev/tty")
            .is_some_and(|n| !n.is_empty())
    })
}

/// i18n_load + set_form_language: the ISO's catalog and the setup form's, which stays English
/// where the installer is not translated.
fn catalogs(i18n: &str, omarchy: &str, lang: &str) -> (Catalog, Catalog) {
    let lang = if i18n::translated(i18n, lang) {
        lang
    } else {
        "en"
    };
    (
        Catalog::iso(i18n, lang),
        Catalog::form(&format!("{omarchy}/default/i18n"), lang),
    )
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

struct Setup {
    f: HashMap<String, String>,
    share: String,
    omarchy: String,
    iso: Catalog,
    form: Catalog,
    locales: Option<Vec<Locale>>,
    presets: HashMap<String, String>,
    defaults: String,
    layouts: Vec<form::Layout>,
    a: Answers,
    geo: Option<std::thread::JoinHandle<(Vec<String>, Option<String>)>>,
    zones: Option<(Vec<String>, Option<String>)>,
}

/// One prompt of the user form.
type Ask = fn(&mut Setup, &mut Ui) -> Result<(), Stop>;

/// The screens before the disk step; `prompts` walks them until the answers are complete.
#[derive(Clone, Copy)]
enum Stage {
    Greeter,
    Language,
    Keyboard,
    /// loadkeys, and the kmscon handoff (exit 75) when the language needs it
    Console,
    User,
    Summary,
}

impl Setup {
    /// Everything read before the first screen: the presets, the answers a kmscon restart
    /// carried over, the catalogs and the lists.
    fn new(f: HashMap<String, String>) -> Setup {
        let share = env_or("OMARCHY_ISO_SHARE", "/usr/share/omarchy-iso");
        let omarchy = env_or("OMARCHY_PATH", "/usr/share/omarchy");
        let presets = preset_file(&env_or("PRESET_FILE", &format!("{share}/preset.json")));

        // The timezone list and the geo guess run while the visitor reads the greeter, unless
        // the timezone is preset and never asked.
        let geo = (!presets.contains_key("timezone")).then(|| {
            std::thread::spawn(|| {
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
                    form::guess_timezone()
                };
                (z, g)
            })
        });

        let defaults = [
            format!("{share}/language-defaults.json"),
            format!("{omarchy}/install/provisioning/language-defaults.json"),
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())
        .unwrap_or_default();
        let mut a = Answers::default();
        let e = &mut a.a;
        e.language = presets.get("language").map_or("en", String::as_str).into();
        if env("resume_stage") == "user" {
            for (k, v) in [
                ("language", &mut e.language),
                ("keyboard", &mut e.keyboard),
                ("keyboard_label", &mut e.keyboard_label),
                ("keyboard_input_method", &mut e.keyboard_input_method),
                ("keyboard_xkb_layout", &mut e.keyboard_xkb_layout),
            ] {
                if let Ok(e) = std::env::var(k) {
                    *v = e;
                }
            }
            e.defer_provisioning = env("defer_provisioning") == "true";
        }
        let (iso, form) = catalogs(&f["i18n"], &omarchy, &a.language);
        let mut s = Setup {
            iso,
            form,
            locales: i18n::read_locales(&env_or(
                "LANGUAGES_JSON",
                &format!("{omarchy}/default/i18n/locales.json"),
            )),
            layouts: form::layouts(),
            defaults,
            presets,
            share,
            omarchy,
            f,
            a,
            geo,
            zones: None,
        };
        if let Some(label) = s.preset("keyboard").map(str::to_string) {
            if let Some(l) = s.layouts.iter().find(|l| l.label == label).cloned() {
                s.a.set_layout(&l);
            }
        }
        s
    }

    fn preset(&self, k: &str) -> Option<&str> {
        self.presets.get(k).map(String::as_str)
    }

    fn translated(&self) -> bool {
        i18n::translated(&self.f["i18n"], &self.a.language)
    }

    fn language_label(&self) -> String {
        match &self.locales {
            Some(l) => i18n::language_label(l, &self.a.language, self.translated()),
            None => self.a.language.clone(),
        }
    }

    fn load_language(&mut self) {
        (self.iso, self.form) = catalogs(&self.f["i18n"], &self.omarchy, &self.a.language);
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

    /// The welcome; true when the visitor picked try mode.
    fn greeter(&self, ui: &mut Ui) -> Result<bool, Stop> {
        let try_layer = env_or(
            "TRY_LAYER",
            &format!(
                "/run/archiso/bootmnt/arch/{}/omarchy-try.sfs",
                std::env::consts::ARCH
            ),
        );
        let mut g = Greeter {
            tagline: self.iso.t("greeter.tagline", &[]),
            hint: self.iso.t("greeter.hint", &[]),
            try_: std::path::Path::new(&try_layer)
                .exists()
                .then(|| self.iso.t("greeter.try", &[])),
            sel: 0,
        };
        let ready = env_or(
            "OMARCHY_GREETER_READY_FILE",
            "/run/omarchy-iso/greeter-ready",
        );
        ui.greeter(&mut g, &ready)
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
        ui.run(&intro, &mut c) == Ok(true)
    }

    /// language_form: Esc asks again; Ctrl+C offers deferring to another owner.
    fn language_form(&mut self, ui: &mut Ui) {
        let Some(locales) = &self.locales else {
            return;
        };
        let rows = i18n::language_rows(locales, &self.f["i18n"], &self.a.language);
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
                Ok(i) => {
                    self.a.language = rows[i].1.clone();
                    self.load_language();
                    return;
                }
                Err(Stop::Sig) if self.owner(ui) => {
                    self.a.defer_provisioning = true;
                    return;
                }
                Err(_) => {}
            }
        }
    }

    /// keyboard_form: Esc goes back (Err(Back)), Ctrl+C asks again.
    fn keyboard_form(&mut self, ui: &mut Ui) -> Result<(), Stop> {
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
                Ok(i) => {
                    let l = self.layouts[i].clone();
                    self.a.set_layout(&l);
                    return Ok(());
                }
                Err(Stop::Back) => return Err(Stop::Back),
                Err(Stop::Sig) => {}
            }
        }
    }

    /// The console takes the keyboard: loadkeys, and the kmscon handoff (the answers so far
    /// printed, exit 75) when its keymap or font must change.
    fn console(&mut self, ui: &mut Ui) {
        if self.a.defer_provisioning {
            return;
        }
        if is_console_tty() {
            let _ = Command::new("loadkeys")
                .args(["-q", &self.a.keyboard])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        if i18n::kmscon_on()
            && (keymap_xkb(&self.a.keyboard) != env("OMARCHY_KMSCON_XKB")
                || kmscon_face(&self.a.language) != env("OMARCHY_KMSCON_FACE"))
        {
            ui.leave();
            self.a.resume_stage = "user".into();
            self.a.print();
            exit(KMSCON_SWITCH)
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

    /// user_form: the timezone (unless preset), the username and the password; Esc steps back
    /// one prompt, and out of the form (Err(Back)) from the first.
    fn user_form(&mut self, ui: &mut Ui) -> Result<(), Stop> {
        let mut asks: Vec<Ask> = vec![Setup::ask_username, Setup::ask_password];
        match self.preset("timezone") {
            Some(tz) => self.a.timezone = tz.into(),
            None => asks.insert(0, Setup::ask_timezone),
        }
        let mut i = 0;
        while i < asks.len() {
            match asks[i](self, ui) {
                Ok(()) => i += 1,
                Err(Stop::Back) if i > 0 => i -= 1,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn ask_timezone(&mut self, ui: &mut Ui) -> Result<(), Stop> {
        let (zones, geo) = self.zones();
        let guess = geo.unwrap_or_else(|| self.timezone_fallback());
        let zones = if zones.is_empty() {
            vec!["UTC".to_string()]
        } else {
            zones
        };
        let zones = form::order_zones(zones, Some(&guess));
        let mut p = Filter::new(
            self.form.t("setupForm.timezoneHeader", &[]),
            self.form.t("setupForm.timezonePlaceholder", &[]),
            zones.clone(),
            10,
        );
        self.a.timezone = zones[ui.run(&self.intro(), &mut p)?].clone();
        Ok(())
    }

    /// Asked again, under a notice, until the name is a valid one.
    fn ask_username(&mut self, ui: &mut Ui) -> Result<(), Stop> {
        let intro = self.intro();
        let mut p = Input::new(
            self.form.t("setupForm.usernamePrompt", &[]),
            self.form.t("setupForm.usernamePlaceholder", &[]),
            false,
        );
        loop {
            let u = ui.run(&intro, &mut p)?;
            let why = match form::check_username(&u) {
                Ok(()) => {
                    self.a.username = u;
                    return Ok(());
                }
                Err(UserErr::Invalid) => "setupForm.usernameInvalid",
                Err(UserErr::Reserved) => "setupForm.usernameReserved",
            };
            p.notice = Some(self.form.t(why, &[]));
        }
    }

    /// The password, typed twice; Esc on the second asks for the first again.
    fn ask_password(&mut self, ui: &mut Ui) -> Result<(), Stop> {
        let intro = self.intro();
        let mut notice = None;
        loop {
            let mut p = Input::new(
                self.form.t("setupForm.passwordPrompt", &[]),
                self.form.t("setupForm.passwordPlaceholder", &[]),
                true,
            );
            p.notice = notice.take();
            let pw = ui.run(&intro, &mut p)?;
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
                Ok(again) if again == pw => {
                    self.a.password = pw;
                    return Ok(());
                }
                Ok(_) => notice = Some(self.form.t("setupForm.passwordMismatch", &[])),
                Err(Stop::Back) => {}
                Err(Stop::Sig) => return Err(Stop::Sig),
            }
        }
    }

    /// The review table; false (the "change" button, or Esc) sends the flow back to the language.
    fn summary(&mut self, ui: &mut Ui) -> Result<bool, Stop> {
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
        ui.run(&self.intro(), &mut c)
    }

    /// keyboard_form, which ends in the console step; a preset keyboard is only loaded.
    fn keyboard_stage(&self) -> Stage {
        if self.a.defer_provisioning || self.preset("keyboard").is_some() {
            Stage::Console
        } else {
            Stage::Keyboard
        }
    }

    /// The screens before the disk step, until the answers are complete. Err is the visitor
    /// giving up: Ctrl+C on the user form or the summary, or Esc with no screen to go back to.
    fn prompts(&mut self, ui: &mut Ui) -> Result<(), Stop> {
        let oem = env("OMARCHY_OEM") == "1";
        let ask_language = !oem && self.preset("language").is_none() && self.locales.is_some();
        let skip_summary = ["language", "keyboard", "timezone"]
            .iter()
            .all(|k| self.preset(k).is_some());
        let mut stage = if !env("resume_stage").is_empty() {
            Stage::User
        } else if !oem && env("OMARCHY_NO_GREETER") != "1" {
            Stage::Greeter
        } else {
            Stage::Language
        };
        loop {
            stage = match stage {
                // Ctrl+C: bash's greeter leaves ISIG on, so SIGINT ends the script with 130 and
                // the screen as it was, without abort's message.
                Stage::Greeter => match self.greeter(ui) {
                    Ok(true) => ui.quit(TRY, ""),
                    Ok(false) => Stage::Language,
                    Err(_) => ui.quit(130, ""),
                },
                Stage::Language => {
                    if ask_language {
                        self.language_form(ui);
                    }
                    self.keyboard_stage()
                }
                // Esc goes back to the language picker; without one, the keyboard is asked again
                Stage::Keyboard => match self.keyboard_form(ui) {
                    Ok(()) => Stage::Console,
                    Err(_) => Stage::Language,
                },
                Stage::Console => {
                    self.console(ui);
                    Stage::User
                }
                Stage::User if self.a.defer_provisioning => return Ok(()),
                // Esc goes back to the keyboard, and through the console step again
                Stage::User => match self.user_form(ui) {
                    Ok(()) if skip_summary => return Ok(()),
                    Ok(()) => Stage::Summary,
                    Err(Stop::Back) => self.keyboard_stage(),
                    Err(e) => return Err(e),
                },
                // "change" (or Esc) on the summary: language, keyboard, then the user form again
                Stage::Summary => match self.summary(ui) {
                    Ok(true) => return Ok(()),
                    Ok(false) | Err(Stop::Back) => Stage::Language,
                    Err(e) => return Err(e),
                },
            }
        }
    }

    /// The answers nobody is asked for: a deferred install's placeholders, or the password's
    /// hash and the hostname.
    fn finish(&mut self, ui: &mut Ui) {
        if self.a.defer_provisioning {
            self.a.keyboard = "us".into();
            self.a.keyboard_label.clear();
            self.a.keyboard_input_method = "none".into();
            self.a.keyboard_xkb_layout.clear();
            self.a.timezone = self.preset("timezone").unwrap_or("UTC").into();
            self.a.username.clear();
            self.a.password.clear();
            self.a.hostname = form::HOSTNAME_DEFAULT.into();
            return;
        }
        if self.a.timezone.is_empty() {
            self.a.timezone = "UTC".into();
        }
        self.a.password_hash = password_hash(&self.a.password)
            .unwrap_or_else(|| ui.quit(1, "openssl passwd -6 failed"));
        let hw = form::hardware_name(
            &env_or("OMARCHY_DMI_DIR", "/sys/class/dmi/id"),
            &env_or("OMARCHY_DEVICE_TREE_MODEL", "/proc/device-tree/model"),
        );
        self.a.hostname = form::generate_hostname(&self.a.username, &hw);
    }

    /// The disk step: the prototype's screens, on the same terminal.
    fn disk_step(&mut self, ui: &mut Ui) -> Result<(), Stop> {
        let disks = disk::disks(&self.f["lsblk"], &self.iso)
            .unwrap_or_else(|m| ui.abort(&self.iso, Some(&m)));
        let pick = disk::Select {
            t: &self.iso,
            disks: &disks,
            uefi: &self.f["uefi"],
            // a deferred install always takes the whole disk
            free: if self.a.defer_provisioning {
                "no"
            } else {
                &self.f["free"]
            },
            language: &self.a.language,
        }
        .run(ui)?;
        self.a.disk = pick.disk;
        self.a.install_target = pick.target.into();
        self.a.only_disk = pick.only;
        Ok(())
    }
}

pub fn main() -> ! {
    let f = crate::flags();
    let logo = ui::load_logo(&f["logo"]);
    let mut s = Setup::new(f);
    let mut ui = Ui::open(logo);
    let done = s.prompts(&mut ui).and_then(|()| {
        s.finish(&mut ui);
        s.disk_step(&mut ui)
    });
    match done {
        Ok(()) => {
            ui.leave();
            s.a.print();
            exit(0)
        }
        // every prompt's Ctrl+C, an Esc with nothing to go back to, a "No" to the only disk
        Err(_) => ui.abort(&s.iso, None),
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
