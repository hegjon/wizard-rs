#!/usr/bin/env python3
"""bench.py (copied from ~/Work/wizard-port, + the rust variant): time to first frame and screen-to-screen latency, gum vs the Go port, in a pty.

For each variant: spawn in a 128x40 pty, time until screen 1's header is on the screen,
press Enter, time until screen 2's header is on the screen, then Ctrl+C.
  gum:   bash doing what the configurator does per screen: draw_screen (gum style logo)
         + gum choose, then the next screen's draw_screen + gum choose.
  proto: omarchy-wizard-proto (disk list, then the mode picker; one process).
Usage: bench.py N [cold]   (cold: drop the page cache before every run; root)
"""
import os, pty, sys, time, select, signal, fcntl, termios, struct, json, statistics

RDIR = os.path.dirname(os.path.abspath(__file__))
DIR = os.environ.get("GODIR", os.path.expanduser("~/Work/wizard-port"))
N = int(sys.argv[1]) if len(sys.argv) > 1 else 5
COLD = len(sys.argv) > 2 and sys.argv[2] == "cold"

GUM = r'''
LOGO=/usr/share/omarchy/logo.txt; P=12
draw_screen() { local s; s=$(gum style --foreground 2 --padding "1 0 0 $P" "$(<"$LOGO")"); [[ -z ${1:-} ]] || s+=$'\n\n'$(gum style --padding "0 0 0 $P" "$1"); printf '\033[H%s\033[K\n\033[J' "${s//$'\n'/$'\033[K\n'}" >/dev/tty; }
draw_screen "Let's select where to install Omarchy..."
d=$(gum choose --header "Select install disk" "/dev/sda (119.2G) - ATA SAMSUNG SSD PM830 [vfat(/boot), ext4(/)]" "/dev/sdb (29.8G) - SanDisk Ultra")
draw_screen "Let's select how to install Omarchy..."
gum choose --label-delimiter $'\t' --header "Select installation mode on /dev/sda" $'Full disk install\tfull_disk' $'Free space install\tfree_space' $'Choose a different disk\tother_disk'
'''
PROTO = [f"{DIR}/omarchy-wizard-proto", "-i18n", f"{DIR}/i18n", "-lsblk", f"{DIR}/fixtures/two.json",
         "-uefi", "yes", "-free", "yes"]
# As the configurator would call it: stdout captured. (With stdout on a TTY, bubbletea's init()
# asks the terminal for its background colour, OSC 11, and waits up to 5 s if nothing answers.)
RUST = [f"{RDIR}/target/x86_64-unknown-linux-musl/release/omarchy-wizard-rs"] + PROTO[1:]
VARIANTS = {"gum": ["bash", "-c", GUM], "proto": ["bash", "-c", 'r=$("$@")', "x"] + PROTO,
            "rust": ["bash", "-c", 'r=$("$@")', "x"] + RUST}
# M2 is a tail every variant writes whole: ratatui only redraws changed cells, so it never re-sends "Select install"
M1, M2 = b"Select install disk", b"mode on /dev/sda"


def run(argv):
    if COLD:
        os.sync()
        open("/proc/sys/vm/drop_caches", "w").write("3\n")
    t0 = time.monotonic()
    pid, fd = pty.fork()
    if pid == 0:
        os.environ["TERM"] = "xterm-256color"
        os.execvp(argv[0], argv)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 128, 0, 0))
    buf, t1, t2, tenter = b"", None, None, None
    while time.monotonic() - t0 < 20:
        r, _, _ = select.select([fd], [], [], 0.02)
        if r:
            try:
                buf += os.read(fd, 65536)
            except OSError:
                break
        if t1 is None and M1 in buf:
            t1 = time.monotonic() - t0
            time.sleep(0.3)  # let it settle, then go to screen 2
            buf = b""
            tenter = time.monotonic()
            os.write(fd, b"\r")
        elif t1 is not None and t2 is None and M2 in buf:
            t2 = time.monotonic() - tenter
            break
    os.write(fd, b"\x03")
    time.sleep(0.2)
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    os.waitpid(pid, 0)
    os.close(fd)
    return t1, t2


res = {v: {"first": [], "next": []} for v in VARIANTS}
for i in range(N):
    for v, argv in VARIANTS.items():
        a, b = run(argv)
        res[v]["first"].append(a)
        res[v]["next"].append(b)
for v, r in res.items():
    f = [x * 1000 for x in r["first"] if x is not None]
    n = [x * 1000 for x in r["next"] if x is not None]
    print(f"{'cold' if COLD else 'warm'} {v:5s} first screen ms: median {statistics.median(f):6.0f} "
          f"min {min(f):6.0f} max {max(f):6.0f} | next screen ms: median {statistics.median(n):6.0f} "
          f"min {min(n):6.0f} max {max(n):6.0f} | n={len(f)}/{len(n)}")
json.dump(res, open(f"{RDIR}/bench-{'cold' if COLD else 'warm'}.json", "w"))
