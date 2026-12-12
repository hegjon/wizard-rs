#!/bin/bash
# tests/matrix.sh BIN OUTDIR: drive the wizard through a fixed set of key scripts on a private tmux
# server and write every screen (with colours), stdout, stderr and the exit code to OUTDIR/NAME.txt.
# The gate for a refactor: run it for the old binary and the new one, then compare the two
# directories with tests/visdiff.py OLD NEW (or `diff -r`). About two minutes a run.
# Needs the omarchy and omarchy-iso checkouts for their catalogs ($OMARCHY_SRC, $OMARCHY_ISO_SRC).
bin=$(realpath "$1"); out=$(realpath -m "$2"); mkdir -p "$out"
repo=$(cd "$(dirname "$0")/.." && pwd)
omarchy=${OMARCHY_SRC:-$HOME/Work/omarchy}
iso=${OMARCHY_ISO_SRC:-$HOME/Work/omarchy-iso-quattro}/configs/airootfs
share=$iso/usr/share/omarchy-iso
logo=/usr/share/omarchy/logo.txt
tmp=$(mktemp -d); trap 'tmux -L wzs kill-server 2>/dev/null; rm -rf "$tmp"' EXIT
mkdir -p "$tmp/dmi"; echo LENOVO >"$tmp/dmi/sys_vendor"; echo "ThinkPad X200" >"$tmp/dmi/product_version"
printf 'Africa/Abidjan\nAmerica/New_York\nEurope/Athens\nEurope/Oslo\nUTC\n' >"$tmp/zones"
echo '{"timezone":"Europe/Athens"}' >"$tmp/preset-tz.json"
echo '{"language":"en","keyboard":"English (US)","timezone":"Europe/Oslo"}' >"$tmp/preset-all.json"
T() { tmux -L wzs "$@"; }

# run NAME SIZE "ENV" "ARGS" KEY...   (SIZE = COLSxROWS)
run() {
  local name=$1 size=$2 env=$3 args=$4; shift 4
  local f=$out/$name.txt o=$tmp/$name.out
  T kill-session -t w 2>/dev/null
  T new-session -d -s w -x "${size%x*}" -y "${size#*x}" \
    "env $env $bin $args >$o 2>$o.err; echo EXIT=\$? >>$o; sleep 30"
  sleep 0.5
  { echo "### start"; T capture-pane -p -e -t w; } >"$f"
  for k in "$@"; do
    T send-keys -t w "$k"; sleep 0.25
    { echo "### after $k"; T capture-pane -p -e -t w; } >>"$f"
  done
  sleep 0.4
  { echo "### stdout"; sed -E 's/^password_hash=.*/password_hash=HASH/' "$o"; echo "### stderr"; cat "$o.err"; } >>"$f"
  grep -q '^EXIT=' "$f" || echo "### NO EXIT (still running)" >>"$f"
  T kill-session -t w 2>/dev/null
}

d="-i18n $repo/i18n -logo $logo"
two="$d -lsblk $repo/fixtures/two.json"; one="$d -lsblk $repo/fixtures/one.json"

# ---- disk-only mode
run d-two-full      120x36 "" "$two -free no" Enter Enter
run d-two-free      120x36 "" "$two -free yes -uefi yes" Enter Down Enter
run d-two-walk      120x36 "" "$two -free yes -uefi yes" Down Up j k G g End Home Enter Down Down Enter Down Enter Enter n Escape Escape C-c
run d-two-bios      120x36 "" "$two -free yes -uefi no" Down Enter Enter Tab Enter Escape Escape Enter Enter y
run d-two-confirm   120x36 "" "$two -free no" Enter Left Right h l Tab N Down Enter Escape Enter Y
run d-one-full      120x36 "" "$one -free no" n
run d-one-bios      120x36 "" "$one -free yes -uefi no" Left Enter
run d-one-uefi      120x36 "" "$one -free yes -uefi yes" Enter Tab Enter Escape Enter Escape C-c
run d-de            120x36 "" "$two -free yes -uefi yes -lang de" Enter Enter Enter
run d-ja            120x36 "" "$two -free yes -uefi yes -lang ja" Enter Enter Enter
run d-80x24         80x24  "" "$two -free yes -uefi yes -lang de" Enter Enter Enter
run d-50x20         50x20  "" "$two -free yes -uefi yes -lang ru" Enter Enter Enter
run d-121x37        121x37 "" "$two -free yes -uefi yes" Enter Enter Enter
run d-badflag       120x36 "" "$two -nope 1"
run d-noarg         120x36 "" "$d -lsblk"
run d-nologo        120x36 "" "-i18n $repo/i18n -logo /nonexistent -lsblk $repo/fixtures/two.json"
run d-eqflag        120x36 "" "-i18n=$repo/i18n -logo=$logo --lsblk=$repo/fixtures/one.json -free=no" y

# ---- setup
base="OMARCHY_PATH=$omarchy OMARCHY_ISO_SHARE=$share OMARCHY_NO_GEO=1 OMARCHY_TIMEZONES_FILE=$tmp/zones"
base+=" OMARCHY_DMI_DIR=$tmp/dmi OMARCHY_GREETER_READY_FILE=$tmp/ready LANGUAGES_JSON=$omarchy/default/i18n/locales.json"
np="$base PRESET_FILE=/nonexistent TRY_LAYER=/nonexistent"
s="setup -i18n $share/i18n -logo $logo -lsblk $repo/fixtures/two.json"
s1="setup -i18n $share/i18n -logo $logo -lsblk $repo/fixtures/one.json"

run s-happy     120x36 "$np" "$s -free no" Enter Enter Enter Enter j o n n y Enter p w Enter p w Enter Enter Enter Enter
run s-try       120x36 "$base PRESET_FILE=/nonexistent TRY_LAYER=$tmp/zones" "$s" Down Up Tab Enter
run s-try-space 120x36 "$base PRESET_FILE=/nonexistent TRY_LAYER=$tmp/zones" "$s" Space
run s-abort-greeter 120x36 "$np" "$s" C-c
run s-abort-tz  120x36 "$np" "$s" Enter Enter Enter C-c
run s-owner     120x36 "$np" "$s -free yes -uefi yes" Enter C-c n C-c Enter Enter y
run s-owner-one 120x36 "$np" "$s1 -free yes -uefi yes" Enter C-c y n
run s-notices   120x36 "$np" "$s -free no" Enter Enter Enter Enter R o o t Enter BSpace BSpace BSpace BSpace r o o t Enter x Enter Enter a Enter b Enter a Enter Escape a Enter a Enter Enter Enter Enter
run s-back      120x36 "$np" "$s -free no" Enter Enter Escape Escape Enter Enter Escape Enter Enter Escape Enter u Enter Escape Escape Escape Enter Enter C-c
run s-change    120x36 "$np" "$s -free yes -uefi yes" Enter Enter Enter Enter u Enter p Enter p Enter Right Enter n o r Enter Enter Enter u Enter p Enter p Enter y Enter Down Enter
run s-filter    120x36 "$np" "$s -free no" Enter d e u Enter g e r Down Up Enter o s l BSpace BSpace C-u a t h Enter C-c
run s-ko        120x36 "$np" "$s -free no" Enter k o r e a Enter Enter Enter u Enter C-c
run s-ja-kms    120x36 "$np OMARCHY_KMSCON=1 OMARCHY_KMSCON_XKB=x OMARCHY_KMSCON_FACE=y" "$s -free no" Enter 日 本 Enter Enter
run s-resume    120x36 "$np OMARCHY_KMSCON=1 resume_stage=user language=ja keyboard=jp106 keyboard_label=Japanese keyboard_input_method=mozc keyboard_xkb_layout= defer_provisioning=false" "$s -free no" Enter u Enter p Enter p Enter Enter Enter Enter
run s-preset-tz 120x36 "$base PRESET_FILE=$tmp/preset-tz.json TRY_LAYER=/nonexistent" "$s -free no" Enter Enter Enter u Enter Escape Escape Enter u Enter p Enter p Enter Enter Enter Enter
run s-preset-all 120x36 "$base PRESET_FILE=$tmp/preset-all.json TRY_LAYER=/nonexistent" "$s -free no" Enter u Enter p Enter p Enter Enter Enter
run s-oem       120x36 "$np OMARCHY_OEM=1" "$s -free no" Enter Enter u Enter p Enter p Enter Enter Enter Enter
run s-nogreeter 120x36 "$np OMARCHY_NO_GREETER=1" "$s -free no" Enter Enter C-c
run s-input-edit 120x36 "$np OMARCHY_NO_GREETER=1" "$s -free no" Enter Enter Enter a b c Left Left X Home Y End Z C-a W Delete C-e BSpace Right C-k Left Left C-u Enter C-c
run s-disk-esc  120x36 "$np OMARCHY_NO_GREETER=1" "$s -free yes -uefi yes" Enter Enter Enter u Enter p Enter p Enter Enter Escape Down Enter Escape Enter Escape Enter n Enter y
run s-80x24     80x24  "$np" "$s -free yes -uefi yes" Enter Enter Enter Enter u Enter p Enter p Enter Enter Enter Enter Enter
run s-50x16     50x16  "$np" "$s -free yes -uefi yes" Enter PageDown PageDown End Home Up Enter End Enter Enter u Enter p Enter p Enter Enter Enter Enter Enter
run s-121x37    121x37 "$np" "$s -free yes -uefi yes" Enter Enter Enter Enter u Enter p Enter p Enter Enter Enter Enter Enter

# ---- emit
( cd "$repo" && CONF=${CONF:-$iso/root/configurator} BIN=$bin tests/emit-vs-bash.sh ) >"$out/emit.txt" 2>&1
echo "emit rc=$?" >>"$out/emit.txt"
ls "$out" | wc -l
