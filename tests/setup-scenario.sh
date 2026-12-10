#!/bin/bash
# tests/setup-scenario.sh NAME KEY... : drive `omarchy-wizard-rs setup` in a 120x36 tmux pane.
# A key of SNAP prints the screen at that point; the eval-able answers and the exit code follow.
# Env: BIN (default: static build), FIX=one|two lsblk fixture, OMARCHY (omarchy checkout),
# ISO (omarchy-iso-quattro checkout), PRESET (preset.json, default none), EXTRA (more env).
cd "$(dirname "$0")/.."
name=$1; shift
bin=${BIN:-$PWD/target/x86_64-unknown-linux-musl/release/omarchy-wizard-rs}
omarchy=${OMARCHY:-$HOME/Work/omarchy}
iso=${ISO:-$HOME/Work/omarchy-iso-quattro}
share=$iso/configs/airootfs/usr/share/omarchy-iso
logo=/usr/share/omarchy/logo.txt; [[ -f $logo ]] || logo=$omarchy/logo.txt
out=${TMPDIR:-/tmp}/ws-$name.out
env="OMARCHY_PATH=$omarchy OMARCHY_ISO_SHARE=$share OMARCHY_NO_GEO=1 PRESET_FILE=${PRESET:-/nonexistent}"
env+=" OMARCHY_GREETER_READY_FILE=${TMPDIR:-/tmp}/ws-ready TRY_LAYER=${TRY_LAYER:-/nonexistent} $EXTRA"
tmux kill-session -t ws 2>/dev/null
tmux new-session -d -s ws -x 120 -y 36 \
  "env $env $bin setup -i18n $share/i18n -logo $logo -lsblk $PWD/fixtures/${FIX:-two}.json >$out 2>$out.err; echo EXIT=\$? >>$out; sleep 5"
sleep 0.6
for k in "$@"; do
  if [[ $k == SNAP ]]; then
    echo "=== screen"; tmux capture-pane -p -t ws | grep -v '^\s*$'
  else
    tmux send-keys -t ws "$k"; sleep 0.3
  fi
done
sleep 0.5
echo "--- out"; cat "$out"; echo "--- err"; cat "$out.err"
