#!/bin/bash
# walk.sh TAG MODE A..I: drive wiz.sh MODE (rs|old|gum) (the configurator in dry mode) with a
# shot per screen. D, E and I stop early; the others walk
# greeter, language, keyboard, timezone, username, password, confirm, review, then:
#   A: review "No, change it" -> language (back1 right after, back2 settled, chvt 1/3 repaint:
#      back2 and repaint must match), Ctrl+C -> another-owner confirm, Esc -> language, then the
#      picker and the configurator are killed.
#   B: review "Yes" -> install mode picker, Esc (one disk: the picker again; stale check as in A),
#      Ctrl+C aborts (exit 1).
#   C: review "Yes" -> mode Enter -> disk Enter -> overwrite confirm, No/Yes focus, Esc, Ctrl+C.
#      Dry mode: nothing is written even past the confirm.
#   D: Ctrl+C on the greeter: the abort on a cleared screen.
#   E: Ctrl+C on the timezone list, with a filter typed: the abort under the prompt.
#   F: as C to the overwrite confirm, then "y": what the wizard leaves for the configurator's
#      dry-run printout.
#   G: Ctrl+C on the review: the abort under the table and the buttons.
#   H: Ctrl+C on the overwrite confirm: the abort under the centred buttons.
#   I: Ctrl+C on the username, with two letters typed: the abort under the input line.
# Keys go to whichever VT is in front, and tty1 runs the real installer: no key is sent
# unless tty3 is.
W=/var/tmp/wizard-rs; T=$1; M=$2; V=$3
K() { [[ $(fgconsole) == 3 ]] || { echo "walk: tty3 is not in front" >&2; exit 1; }; $W/keyinjector "$@"; }
K=K
shot() { sleep "${2:-1.5}"; $W/shot.sh "$T-$1"; }
stale() { shot "$1-back1" 0.3; shot "$1-back2" 1.5; chvt 1; sleep 1; chvt 3; shot "$1-repaint" 2; }
pgrep -f '/var/tmp/wizard-rs/[s]ession\.sh' >/dev/null || { echo "walk: no session" >&2; exit 1; }
echo "$W/wiz.sh $M" >$W/cmd.fifo
sleep 4; shot 00-greeter 0
if [[ $V == D ]]; then
  $K ctrl+c; shot 01-abort 2
  echo "$(date +%T) walk $T $V done" >>$W/wiz.log; exit 0
fi
$K enter; shot 01-language
$K enter; shot 02-keyboard
$K enter; shot 03-timezone 4
if [[ $V == E ]]; then
  $K text:os; shot 04-timezone-os 1
  $K ctrl+c; shot 05-abort 2
  echo "$(date +%T) walk $T $V done" >>$W/wiz.log; exit 0
fi
$K enter; shot 04-username
if [[ $V == I ]]; then
  $K text:dh; shot 05-username-dh 1
  $K ctrl+c; shot 06-abort 2
  echo "$(date +%T) walk $T $V done" >>$W/wiz.log; exit 0
fi
$K text:dhh enter; shot 05-password
$K text:pw1 enter; shot 06-confirmpw
$K text:pw1 enter; shot 07-review 3
if [[ $V == G ]]; then
  $K ctrl+c; shot 08-abort 2
elif [[ $V == H ]]; then
  $K enter; shot 08-mode 4
  $K enter; shot 09-overwrite 3
  $K ctrl+c; shot 10-abort 2
elif [[ $V == A ]]; then
  $K right; shot 08-review-no 1
  $K enter; stale 09-language
  $K ctrl+c; shot 10-owner
  $K esc; stale 11-language
  # this walk's own: tty1's installer runs the same wizard, without the -i18n flag
  pkill -f '/var/tmp/wizard-rs/iso/root/[c]onfigurator'; pkill -f '[o]marchy-wizard-rs setup -i18n /var/tmp/wizard-rs/'; pkill -x gum
  sleep 2
elif [[ $V == C || $V == F ]]; then
  # Into the overwrite confirm (real disks, the configurator's disk notice). Esc there is "No".
  $K enter; shot 08-mode 4
  $K enter; shot 09-disk 3
  $K enter; shot 10-overwrite 3
  if [[ $V == F ]]; then
    $K text:y; shot 11-after-yes 1; shot 12-after-yes-settled 4
    echo "$(date +%T) walk $T $V done" >>$W/wiz.log; exit 0
  fi
  $K right; shot 11-overwrite-no 1
  $K left; shot 12-overwrite-yes 1
  $K esc; stale 13-after-no
  $K ctrl+c; shot 14-abort 2
else
  $K enter; shot 08-mode 4
  $K esc; stale 09-mode
  $K ctrl+c; shot 10-abort 2
fi
echo "$(date +%T) walk $T $V done" >>$W/wiz.log
