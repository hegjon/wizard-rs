# omarchy-wizard-rs

A Rust port of the [Omarchy ISO](https://github.com/omacom-io/omarchy-iso) installer's prompt flow.
The configurator currently draws these screens with bash and [gum](https://github.com/charmbracelet/gum).
This port draws them with [ratatui](https://ratatui.rs) and crossterm instead.

It is a twin of the Go prototype [wizard-go](https://github.com/hegjon/wizard-go) (`omarchy-wizard-proto`):
both take the same flags, read the same i18n catalogs and show the same screens.

**Status:** prototype. It is not wired into the configurator yet.

## What it covers

- **Setup:** the greeter (install or try), language, keyboard, the "who owns this machine" confirm,
  username and password, timezone and the summary.
- **Disk screens:** disk picker, install mode (whole disk, free space, other disk) and the overwrite confirm.
- **JSON:** `user_configuration.json` and `user_credentials.json`, built from the configurator's own templates.
- **Translations:** all 40 languages of the ISO's catalogs, including the switch to kmscon for scripts
  the Linux console can't draw (CJK, for example).

Screens are drawn on `/dev/tty`, so `answers=$(omarchy-wizard-rs setup)` captures only the answers.
It doesn't use gum and sends no terminal queries (no OSC 11, no DA1),
so nothing hangs on a console that doesn't answer.

They are drawn on the main screen, from a cleared one, not on the alternate screen.
When the wizard ends, the last step's text stays on screen, and after Ctrl+C the prompt under it too;
whatever is printed next (the abort message, the configurator's next step) follows it, as it does after gum.

## Build

```sh
cargo build --release --target x86_64-unknown-linux-musl   # static binary
```

The release profile is size-optimised (`opt-level = "s"`, LTO, stripped, `panic = "abort"`).
`aarch64-unknown-linux-musl` builds the same way.

## Usage

Three entry points share one binary.

### Disk screens

```sh
omarchy-wizard-rs [-lang en] [-i18n DIR] [-logo FILE] [-lsblk FIXTURE.json] [-uefi auto|yes|no] [-free auto|yes|no]
```

On success, stdout gets a single line:

```json
{"disk":"/dev/sda","install_target":"full_disk"}
```

| Exit | Meaning |
|---|---|
| 0 | chosen |
| 1 | aborted; `abort.default` on stderr |
| 130 | Ctrl+C |

`-lsblk` reads a saved `lsblk -J` tree instead of the machine's disks (see `fixtures/`).
Without it, the boot disk is left out of the list.

### Setup

```sh
answers=$(omarchy-wizard-rs setup [-i18n DIR] [-logo FILE] [-lsblk FIXTURE.json] [-uefi ..] [-free ..]); rc=$?
eval "$answers"
```

Setup runs the whole flow and ends with the disk screens.
stdout gets shell assignments with `%q`-style quoting:

`language keyboard keyboard_label keyboard_input_method keyboard_xkb_layout defer_provisioning
timezone username password password_hash hostname disk install_target resume_stage`

| Exit | Meaning |
|---|---|
| 0 | done |
| 1 | aborted; `abort.default` and `abort.retry` on stderr |
| 75 | switch to kmscon: the answers so far are printed with `resume_stage=user`; export them and rerun under kmscon to continue |
| 76 | try mode was picked on the greeter |

Setup reads these environment variables:

| Group | Variables |
|---|---|
| Paths | `OMARCHY_PATH`, `OMARCHY_ISO_SHARE`, `PRESET_FILE`, `LANGUAGES_JSON`, `TRY_LAYER`, `OMARCHY_GREETER_READY_FILE`, `OMARCHY_TIMEZONES_FILE` |
| Behaviour | `OMARCHY_OEM`, `OMARCHY_NO_GREETER`, `OMARCHY_NO_GEO` |
| kmscon | `OMARCHY_KMSCON`, `OMARCHY_KMSCON_XKB`, `OMARCHY_KMSCON_FACE` |
| Hardware name | `OMARCHY_DMI_DIR`, `OMARCHY_DEVICE_TREE_MODEL` |
| Resume | `resume_stage` plus the answer variables above |

### Emit

```sh
omarchy-wizard-rs emit full_disk|free_space
```

Prints the configurator's dry-run block (user configuration and credentials JSON), built from the answers in the environment.

## Tests

```sh
cargo test --release --target x86_64-unknown-linux-musl
tests/emit-vs-bash.sh        # emit vs the configurator's own JSON writers, cut live out of the configurator
tests/setup-scenario.sh NAME KEY...   # drive `setup` in a tmux pane
tests/disk-scenario.sh NAME "ARGS" KEY...   # drive the disk screens in a tmux pane
tests/matrix.sh BIN OUTDIR   # 40 key scripts: every screen, stdout, stderr and exit code into OUTDIR
tests/visdiff.py OLD NEW     # compare two matrix runs cell by cell; exit 1 when a screen differs
```

`matrix.sh` and `visdiff.py` are the gate for a refactor: run the matrix for the binary before and after, and no screen may differ.
`p14s/` drives the ISO's configurator in dry mode on a real console (kmscon on tty3) with a screenshot per screen,
for the wizard, the ISO's own copy of it and gum; `p14s/walk.sh` lists the walks.

`emit-vs-bash.sh` needs an [omarchy-iso](https://github.com/omacom-io/omarchy-iso) checkout (`CONF=`).
`setup-scenario.sh` and `matrix.sh` also need an [omarchy](https://github.com/basecamp/omarchy) checkout
(`OMARCHY=`, `ISO=`; for `matrix.sh`, `OMARCHY_SRC=`, `OMARCHY_ISO_SRC=`).

## Layout

| Path | Contents |
|---|---|
| `src/main.rs` | flags and the three entry points |
| `src/flow.rs` | `setup`: the stages before the disk step, then the disk step |
| `src/disk.rs` | lsblk and disk candidates, the disk screens |
| `src/ui.rs` | the shared screen frame, the greeter, list, filter, input and confirm prompts |
| `src/term.rs` | taking the terminal and giving it back |
| `src/form.rs` | keyboard layouts, timezones, hostname |
| `src/i18n.rs` | the ISO and setup-form catalogs |
| `src/emit.rs` | JSON output from `templates/` |
| `templates/` | the configurator's heredoc bodies, unchanged |
| `i18n/` | the ISO's catalogs |
| `ref/` | the bash this was ported from, for reference; `keyboard-layouts.sh` is compiled in |
| `fixtures/` | `lsblk -J` trees for tests |
| `PORT-NOTES.md` | line-by-line notes on the bash behaviour, and the ThinkPad X200 and P14s console results |
| `tests/` | the emit parity test, the tmux scenarios, the refactor gate |
| `p14s/` | the real-console harness |
| `bench.py` | startup and step latency against gum and the Go prototype |

## License

MIT, see [LICENSE](LICENSE).

`i18n/`, `templates/` and the configurator parts of `ref/` are copied from
[omarchy-iso](https://github.com/omacom-io/omarchy-iso) (MIT, Copyright (c) 2026 Anton Hvornum).
`ref/setup-form.part.sh`, `ref/sf-prompts.sh` and `ref/keyboard-layouts.sh` come from
[omarchy](https://github.com/basecamp/omarchy) (MIT, Copyright (c) David Heinemeier Hansson).
These copies stay under their original copyright.
