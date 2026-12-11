#!/bin/bash
# tests/disk-scenario.sh NAME "ARGS" KEY... : wizard-port's scenario.sh with the binary as $BIN
# (default: this crate's static build). FIX=one|two picks the lsblk fixture.
cd "$(dirname "$0")/.."
name=$1 args=$2; shift 2
bin=${BIN:-./target/x86_64-unknown-linux-musl/release/omarchy-wizard-rs}
out=${TMPDIR:-/tmp}/wr-$name.out
tmux kill-session -t wr 2>/dev/null
tmux new-session -d -s wr -x 120 -y 36 "$bin -i18n ./i18n -lsblk fixtures/${FIX:-two}.json $args >$out; echo EXIT=\$? >>$out; sleep 5"
sleep 0.5
for k in "$@"; do tmux send-keys -t wr "$k"; sleep 0.3; done
sleep 0.3
tmux capture-pane -p -t wr | sed -n '12,$p' | grep -v '^\s*$'
echo "--- out"; cat $out
