# Port notes: configurator prompt flow -> Rust

Source of truth: omarchy-iso-quattro configs/airootfs/root/configurator (C),
omarchy install/provisioning/setup-form.sh (SF), usr/share/omarchy-iso/i18n.sh.

## Greeter (C 137-299)
- choices: [t greeter.hint] (+ [t greeter.try] if -f $TRY_LAYER). selected style \e[0m, other \e[90m. centred by display width.
- rows: content_h=logo_h+4+last, top=max(0,(rows-content_h)/2); logo_row=top+1 (1-based), tagline_row=top+logo_h+2, hint_row=top+logo_h+4.
- logo fg 2 padded PADDING_LEFT=(cols-LOGO_WIDTH)/2. ttfx colorshift animation (green/brightgreen/cyan; kmscon: 9ece6a/7dcfff) — Rust: own colorshift or static.
- ready marker ${OMARCHY_GREETER_READY_FILE:-/run/omarchy-iso/greeter-ready}: write /proc/uptime first field if absent, after first frame.
- keys: Enter -> selected (0 install,1 try); Space -> try if offered; Down -> selected=last; Up -> 0. Other keys ignored. Resize -> redraw.
- exit: clear screen, cursor shown. greeter_choice=install|try.

## abort: say abort.default (or msg); blank; say t abort.retry ./.automated_script.sh; exit 1
## step: measure, draw_screen(title) (logo + title), echo.  notice: spinner pulse with title for ${2:-2}s.

## language_form (C 490-522)
- skipped when preset_language set or locales.json unreadable.
- screen: clear_logo; blank; say keyboard.intro; say fg8 keyboard.anotherOwner; blank; filter h10 header language.header over language_rows labels.
- language_rows: all entries of locales.json; label=.name if code translated (ISO i18n dir has <code>.json AND i18n_translated) else .englishName; sort current language first, then label (^Í->I, ^Č->C) ascii_downcase.
- Enter (non-empty) -> language=code. Ctrl+C -> confirm_prepare_for_another_owner -> yes: defer_provisioning=true, return. Esc / declined: loop.
- then i18n_load language; set_form_language: FORM_LANGUAGE=lang if i18n_translated else en; KEYBOARD_DEFAULT = language-defaults.json[lang].keyboard // "English (US)"; TIMEZONE_FALLBACK = [lang].timezone // UTC.

## keyboard_form (C 526-579)
- preset_keyboard: row of layouts with that label; input_method default none; no prompt.
- step keyboard.intro; if !i18n_translated(language): say fg8 "The installer stays in English. Omarchy will be in <language_label> once installed." + blank.
- omarchy_prompt_keyboard: 0 -> done; Esc -> language_form, if deferred return, loop; Ctrl+C -> loop; else abort.
- after: loadkeys (bash side); kmscon switch if xkb/face changed (bash side, exit 75 + resume).

## owner confirm (C 609-616): clear_logo, blank, say owner.title, say fg8 owner.detail, blank, confirm owner.yes/owner.no prompt owner.prompt.

## user_form / user_step (C 622-690)
- step keyboard.intro; timezone = preset or prompt; username; password; hash openssl passwd -6; hostname generate.
- any nonzero: Esc -> keyboard_form (deferred? return) loop; Ctrl+C -> abort (exit 1).
- summary skipped if all three presets set.
- region=$(cd $OMARCHY_ISO_SHARE && python -m orchestrator.region "$timezone") || global.
- table rows (tab sep, gum table -p, indented PADDING_LEFT): summary.field/summary.value header; language (unless preset) language_label; keyboard (unless preset) keyboard_label||keyboard; timezone (unless preset); region (unless global); username; password '*'x len.
- blank; confirm common.yes/common.change prompt summary.prompt; yes->break; no-> language_form (deferred? return), keyboard_form (deferred? return), loop.

## setup-form.sh prompts (SF)
- form text: catalogs [lang/cli.json (if code ok+readable), en/cli.json]; first catalog that has key wins; else key. %1..%n replaced.
- keyboard: gum choose h10 --selected default header setupForm.keyboardHeader; labels only (cursor starts on default). Esc ->1, Ctrl+C->130.
- username: gum input placeholder setupForm.usernamePlaceholder prompt setupForm.usernamePrompt (prompt fg #845DF9). Validate pattern -> reserved -> (taken: installer never) ; notices 1s: usernameReserved/usernameTaken/usernameInvalid. Loop.
- password: input --password placeholder passwordPlaceholder prompt passwordPrompt; then confirmPlaceholder/confirmPrompt. ok if nonempty and equal; else notice passwordBlank (if empty) / passwordMismatch, 1s, loop from first.
- Each input: Esc -> return 1, Ctrl+C -> 130 (user_step: Esc -> keyboard_form; 130 -> abort).
- timezone: gum filter h10 header setupForm.timezoneHeader placeholder setupForm.timezonePlaceholder; zones from `timedatectl list-timezones`, guess moved first when member. empty -> UTC.
- gum styles: confirm prompt fg6, selected fg0 bg2, unselected fg7 bg0. COLORTERM truecolor.

## run_partition_decide (C 1045-1135) — free-space path; rc 0 = go, 1 = back to mode picker
1. step bitlocker.checking(disk); bl=detect_bitlocker. If found: say fg1 bitlocker.found(bl); say bitlocker.hint; say bitlocker.suspend; blank; confirm common.back / bitlocker.quit prompt space.prompt; no -> abort(bitlocker.abort); return 1.
2. step esp.checking(disk); win=detect_windows_esp; found: say esp.found(win); say esp.own; else say esp.new.
3. step space.analyzing(disk); partprobe; settle_devices.
4. pt=partition_table_type(disk). empty: size=lsblk -bdno SIZE; if >0: start=MiB, end=(size-MiB)/MiB*MiB, info="start end end-start", needs_mklabel=true. else info=largest_free_region.
5. info empty -> not_enough_space 0 (returns 1).
6. EFI_START=ceil(start,MiB); EFI_END=EFI_START+2GiB; ROOT_START=ceil(EFI_END+1,MiB); ROOT_END=floor(end,MiB).
   ROOT_END<=ROOT_START -> not_enough_space FREE_SIZE. INSTALL_MAX=ROOT_END-EFI_START < 32GiB -> not_enough_space INSTALL_MAX.
7. confirm_install(t freeSpace.title to_gb(INSTALL_MAX), t freeSpace.prompt disk) || return 1. kernel_choice=detect_kernel.

## disk_form (C 1235-1275)
- boot_source=findmnt -no SOURCE /run/archiso/bootmnt; exclude=get_root_disk(boot_source); disks=install_disk_candidates(exclude); none -> abort(disk.none).
- exactly one -> disk=it, only_disk=true, no prompt. Else step disk.intro; options = get_disk_info(dev) each; gum choose header disk.header; Esc -> ask again; Ctrl+C -> abort. disk = first field.
## open_partition_tool (unused by flow? check) step tool.title(disk); say tool.hint; fg8 tool.warning; fg8 tool.tip; confirm tool.open/common.back prompt tool.prompt(disk); yes -> cfdisk.
## requires_full_disk_install: no pt type -> yes; else no largest_free_region -> yes.
## install_mode_form: free_space offered iff /sys/firmware/efi && !full_disk_only; other_disk offered iff !only_disk. choices from install_mode_choices(free, other) labelled mode.fullDisk/mode.freeSpace/mode.otherDisk. single -> no prompt (asked=false). else step mode.intro; choose header mode.header(disk).
## confirm_disk_overwrite: if !only_disk: python3 shared-esp.py disk -> out "part\tsystems" -> warn sharedEsp.found(part,systems)+sharedEsp.consequence; probe failure -> sharedEsp.unreadable(disk)+consequence. confirm_install(overwrite.warning, overwrite.prompt(get_disk_info disk), with-firmware-notice, warn_h, warn_d).
## select_installation loop:
- full_disk_only=requires_full_disk_install. if so mode=full_disk asked=false else install_mode_form; Esc -> other_disk; Ctrl+C -> abort.
- full_disk: confirm ok -> target full_disk; declined && !asked: only_disk -> abort, else disk_form. (declined && asked -> loop to mode picker)
- free_space: run_partition_decide ok -> target free_space.
- other_disk: disk_form.

## main flow (C 1426-1527)
- defaults: defer=false target=full_disk only_disk=false oem=false. `--oem` needs /usr/share/omarchy-iso/oem-install (else "OEM install requires an OEM ISO" stderr, exit 1); oem=defer=true.
- resume: kmscon_take_answers -> eval; i18n_load language; set_form_language.
- no resume_stage: (not kmscon) wait_for_stable_terminal; i18n_console_font $(tty); i18n_load language; !oem: greeter (try -> start_try; greeter again) ; language_form. then !defer -> keyboard_form.
- !defer -> user_step.
- defer: keyboard=us im=none xkb="" username=password=password_hash="" hostname=omarchy timezone=${preset_timezone:-UTC}.
  oem: disk=$(python3 oem-disk.py)||exit 1; clear_logo; say "OEM install: preparing $disk for another owner"; stage fw.
  else: disk_form; stage fw; until confirm_disk_overwrite: only_disk && abort; disk_form.
  target=full_disk.
- else: disk_form; stage fw; select_installation.
- `dry` arg ($1): clear. write_user_files. free_space: write_free_space_config "$@"; dry -> print_dry_run_files; exit 0. full disk JSON follows.
## stage_qualcomm_firmware (C 803-856): disk-independent, needs qcom-firmware-extract + devicetree; fills firmware_notice_lines (first line fg1, rest plain, then blank) shown by confirm_install with-firmware-notice.

## ARCHITECTURE DECISION
Rust binary owns every screen + writes both JSON files. Bash keeps a thin driver:
- runs firmware staging in background before launching Rust, writing notice lines to a file (Rust waits for it at the overwrite confirm),
- try mode: Rust exits 10 -> bash start_try -> relaunch,
- kmscon: Rust writes answers (shell assignments) + exits 75 -> bash kmscon_save_answers/relaunch; resume passes answers file back,
- OEM disk pick stays python oem-disk.py (Rust runs it).
Rust shells out for probes only (lsblk, parted, findmnt, blkid, python3 shared-esp.py, openssl, timedatectl, curl, loadkeys).

## Step 1 done: the JSON (src/emit.rs)
- templates/{full_disk.json,free_space.json,disk_encryption}.in are the configurator's heredoc
  bodies cut out with awk; `emit::expand` does bash's unquoted-heredoc expansion ($x, ${x:-d}).
  No hand-written JSON, so the key order and spacing cannot drift.
- `jq_rsa` = `echo -n "$s" | jq -Rsa` incl. echo eating a lone -n/-e/-E option word.
- `omarchy-wizard-rs emit full_disk|free_space` prints the dry-run block from env vars.
- tests/emit-vs-bash.sh cuts write_user_files, write_free_space_config and the full-disk tail
  live out of the configurator and diffs: 14/14 identical (plain, deferred, aarch64, korean IM,
  odd size, hostile/empty/-n/-neE passwords).

## Step 2 done: the prompt flow (`omarchy-wizard-rs setup`, src/{ui,flow}.rs)
Contract with the configurator (assistant's design, not yet reviewed by Jonny):
- `answers=$(omarchy-wizard-rs setup [-i18n DIR] [-logo F] [-lsblk FIX]) ; rc=$?` then `eval "$answers"`.
  stdout = shell assignments, %q-style quoted: language keyboard keyboard_label keyboard_input_method
  keyboard_xkb_layout defer_provisioning timezone username password password_hash hostname disk
  install_target resume_stage. The TUI draws on /dev/tty; stderr carries abort.* only.
- rc 0 done -> `omarchy-wizard-rs emit "$install_target"` (or bash writers) as today.
  rc 1 aborted (abort.default + abort.retry already on stderr). rc 75 kmscon switch: answers so far
  printed with resume_stage=user; rerun under kmscon with them exported -> starts at timezone.
  rc 76 try mode picked on the greeter (Space; only offered when $TRY_LAYER exists).
- Env read: OMARCHY_PATH OMARCHY_ISO_SHARE PRESET_FILE LANGUAGES_JSON TRY_LAYER OMARCHY_GREETER_READY_FILE
  OMARCHY_KMSCON OMARCHY_KMSCON_XKB OMARCHY_KMSCON_FACE OMARCHY_DMI_DIR OMARCHY_DEVICE_TREE_MODEL OMARCHY_OEM.
Verified in tmux (tests/setup-scenario.sh): happy path, try (76), Ctrl+C abort on greeter/timezone (1, both
messages), owner deferral (Ctrl+C on language -> confirm -> straight to disk), invalid username / password
mismatch notices, summary "change" -> language, disk Esc re-asks, ko untranslated note, kmscon switch
(75, resume_stage=user) + resume -> summary -> 0. Answers from a real `setup` run fed through
tests/emit-vs-bash.sh (ANSWERS=file): bash writers and `emit` byte-identical.
Still bash-only / not in the Rust disk screens yet: shared-ESP warning (shared-esp.py), firmware notice
lines, bitlocker/ESP checks of run_partition_decide (stay in bash, after setup returns free_space).
Not wired into the configurator yet; not yet run on the x200 under kmscon.

## x200 (ThinkPad X200, Core 2 Duo, 2 cores) under kmscon, 2026-12-10 (disk screens only)

Load: `load.sh on` = one `nice 19 ionice -c3` sha256sum loop per core (2 sha256sum, loadavg 2-4).
kmscon started on tty3 with the ISO flags (`run.sh`), wizard driven by `keyinjector`, frames grabbed with ffmpeg kmsgrab.

### Stale screen after Esc (confirm -> mode picker), 7 runs per cell, rs/go interleaved

Stale = frame 1.5 s and 2.1 s after Esc differs from the frame after `chvt 1; chvt 3` forced repaint.

| kmscon | load | Rust (ratatui) | Go proto |
|---|---|---|---|
| 10.1.0 | sha256sum | 1/7 stale | 2/7 stale (1 never repainted after Esc) |
| 10.1.0 | idle | 0/7 | 1/7 (only the top-left line) |
| 10.1.3 | sha256sum | 0/7 | 0/7 |
| 10.1.3 | idle | 0/7 | 0/7 |

kmscon 10.1.3 logged 26 `atomic pageflip failed` lines (24 under load) and recovered each time.
All 56 runs exited rc=130 (Ctrl+C at the end, as scripted).

### Startup and step latency (bench.py, ms, median (max))

| | idle warm first | idle next | load warm first | load next | idle cold first | load cold first |
|---|---|---|---|---|---|---|
| gum (bash) | 422 (497) | 419 | 602 (694) | 565 (621) | 543 | 806 |
| Go proto | 32 (34) | 17 | 37 (90) | 17 (34) | 118 | 200 |
| Rust | 18 (20) | 4 | 21 (33) | 3 (21) | 64 | 86 |

The scripts (x200/: session.sh, kfix.sh, matrix.sh, check.py, ...), the kmsgrab shots and per-run verdicts
were removed from the tree; they are in commit ed2319f (`git show ed2319f --stat`).

## Simplification, 2026-12-12 (no screen change but the exits)

Structure: main.rs split into term.rs and disk.rs; a prompt ends in `Result<T, Stop>` (Back = Esc,
Sig = Ctrl+C); the disk screens are select_installation's two loops over disk_form, install_mode_form and
confirm_disk_overwrite; `Ui` owns the terminal; one `Catalog` for both string families.
Gate: tests/matrix.sh before and after each commit, 41/41 cases cell for cell (tests/visdiff.py).

The screens are drawn on the main screen, not the alternate one. Before, an abort printed the last frame
back from a saved copy of ratatui's buffer; now the frame is simply still there, the cursor goes under it
and the abort lines follow. What changed on exit:
- exit 0, 75 and 76 leave the last step's logo and text (the greeter: a cleared screen), where the
  alternate screen gave back whatever was on the console before the wizard.
- stderr carries the three abort lines only (it used to carry the whole redrawn frame).
- after Ctrl+C on a confirm, the saved-frame replay painted the cell between the two buttons in the
  focused button's colour. It no longer does.

P14s (Gen 2a), kmscon 10.1.3 on tty3, 121x30, the ISO's configurator in dry mode (p14s/walk.sh), the new
binary against the ISO's own (HEAD before these commits), kmsgrab shots compared pixel for pixel:
A 16/16, B 11/13, C 6/17, D 2/2, E 5/6, G 6/9, H 9/11, I 6/7 shots identical. Every difference is the
cursor's blink phase (one cell), the greeter's animation frame, the password hash's salt in the dry-run
printout, or the one button-margin cell above (G and H's abort shot).

Against gum 2.0.2 on the same walks there were four differences, all older than these commits. They are
fixed in the next section.

## Bug fixes and gum differences, 2026-12-14

One commit each, gated by tests/matrix.sh (34/41 cells identical to 887aeef; the other 7 are the
intended Ctrl+C changes below) and checked against gum 2.0.2 in tmux with the ISO's
`GUM_*_SHOW_HELP=false`.

Bugs:
- Esc on the language list after the keyboard step went straight to the keyboard list. It now goes
  through the console step, as keyboard_form does.
- is_console_tty asked /dev/tty, which is always the console. It now reads stdin's link, as bash's `tty`
  does.
- The greeter ready marker now holds the boot-to-logo seconds (/proc/uptime) and is written once, only
  if absent.
- A preset timezone no longer starts the geo lookup or reads the zone list.
- When ttfx cannot be spawned, onlcr is turned off again and the animation is not retried each frame.
- No disk aborts with the retry hint, as bash's abort() does.

gum differences:
- Ctrl+C: bubbletea erases the last line of the prompt's view on its way out, and the abort message
  starts on that line. gum input loses its input line, gum filter its last list row and gum confirm its
  buttons. gum choose's view ends in an empty line, so nothing visible goes. The wizard now does the
  same (`Prompt::BLANK_TAIL`).
- Ctrl+C on the review: bash takes any non-zero `gum confirm` as "change" and goes to the language list.
  The wizard now does too (it used to abort).
- Ctrl+C on the greeter: the bash greeter dies of the SIGINT, so the configurator exits 130 with the
  greeter still on screen. The wizard now does the same (it used to abort on a cleared screen). The
  animation gets SIGTERM, not SIGKILL, so it cannot stop in the middle of an escape sequence.
- Filter keys: gum filter's query is a bubbles textinput, as gum input's line is. Both now share one
  editor (`TextLine`):
  - Left/Right, Home/End, Ctrl+A/E/B/F and Alt+B/F (or Ctrl/Alt+Left/Right) move in the line.
  - Delete, Ctrl+D/H, Ctrl+U (to the start), Ctrl+K (to the end), Ctrl+W/Alt+Backspace (a word back) and
    Alt+D/Alt+Delete (a word on) delete.
  - In a password, a word is the whole line.
  - Home and End no longer move the list.
  - Up/Down, Ctrl+K/P and Ctrl+J/N move the list round without matching again. So after Ctrl+K the list
    still shows the old query's matches until the next key, as gum's does.
  - A new query keeps the current row (clamped) instead of going back to the first.
