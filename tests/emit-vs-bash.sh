#!/bin/bash
# Parity: the configurator's own JSON code (cut live out of the configurator, not from ref/) vs
# `omarchy-wizard-rs emit`, over a set of answer cases. Prints one line per case; exit 1 on a diff.
set -u
cd "$(dirname "$0")/.."
CONF=${CONF:-$HOME/Work/omarchy-iso-quattro/configs/airootfs/root/configurator}
BIN=${BIN:-target/release/omarchy-wizard-rs}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The full-disk tail ("# Setup partition layout" .. the heredoc's _EOF_) and the free-space writer.
# cut START END: from the line matching START to the first line matching END outside a heredoc
# (heredoc bodies hold JSON, so a bare "}" or "_EOF_" inside one is not the end).
cut() {
  awk -v start="$1" -v end="$2" '
    !f && $0 ~ start { f = 1 }
    !f { next }
    { print }
    h { if ($0 ~ /^\t*_EOF_$/) { h = 0; if (lasthd ~ end) exit } ; next }
    /<<-?_EOF_/ { h = 1; lasthd = $0; next }
    $0 ~ end { exit }
  ' "$CONF"
}
# The full-disk tail ends with the user_configuration.json heredoc; the writers are functions.
cut '^# Setup partition layout' '>user_configuration.json' >"$work/full.sh"
cut '^write_free_space_config[(][)] [{]' '^}$' >"$work/free.sh"
cut '^write_user_files[(][)] [{]' '^}$' >"$work/cred.sh"
for f in full free cred; do [[ -s $work/$f.sh ]] || { echo "could not cut $f.sh out of $CONF"; exit 1; }; done

bash_side() { # $1 = target
  (
    cd "$work"
    lsblk() { echo "$disk_size"; }
    detect_kernel() { echo "$kernel_choice"; }
    say() { :; }
    if [[ $iso_arch == aarch64 ]]; then
      limine_efi_binary="limine_aa64.efi"
      archinstall_custom_servers='            {"url": "https://arm-mirror.omarchy.org/$arch/$repo"}'
    else
      limine_efi_binary="limine_x64.efi"
      archinstall_custom_servers='            {"url": "https://mirror.omarchy.org/$repo/os/$arch"},
            {"url": "https://mirror.rackspace.com/archlinux/$repo/os/$arch"},
            {"url": "https://geo.mirror.pkgbuild.com/$repo/os/$arch"}'
    fi
    source ./cred.sh
    if [[ $1 == free_space ]]; then source ./free.sh; write_free_space_config; else source ./full.sh; fi
    write_user_files
    echo -e "User Configuration:"; cat user_configuration.json
    echo -e "\n\nUser Credentials:"; cat user_credentials.json
    rm -f user_configuration.json user_credentials.json
  )
}

fails=0 n=0
run() { # name target, answers from the environment
  local name=$1 target=$2
  bash_side "$target" >"$work/bash.out" 2>&1
  "$BIN" emit "$target" >"$work/rust.out" 2>&1
  n=$((n + 1))
  if cmp -s "$work/bash.out" "$work/rust.out"; then
    echo "same  $name ($(wc -c <"$work/rust.out") bytes)"
  else
    fails=$((fails + 1)); echo "DIFF  $name"; diff "$work/bash.out" "$work/rust.out" | head -20
  fi
}

export language=en keyboard=us keyboard_label="English (US)" keyboard_input_method=none keyboard_xkb_layout=
export defer_provisioning=false timezone=UTC username=jonny password=hunter2 hostname=jonny-lenovo-x200
export password_hash='$6$abcdefgh$WkFOUlzOp9ZK0eNxsvmG5DkhTYjBgGqGL1.Dq3Az6pp/8mF3v0r0.2u6sqCQfOdRbrClnV4Yu3J3/w6O3Eo.a/'
export kernel_choice=linux-omarchy iso_arch=x86_64 OMARCHY_SETTINGS_PACKAGE=omarchy-settings OMARCHY_RUNTIME_PACKAGE=omarchy
export disk=/dev/sda disk_size=128035676160
export needs_mklabel=false EFI_START_B=1048576 EFI_END_B=2148532224 ROOT_START_B=2148532224 ROOT_END_B=68718428160

# ANSWERS=file: one case from `omarchy-wizard-rs setup` output (eval-able assignments).
if [[ -n ${ANSWERS:-} ]]; then
  set -a; source "$ANSWERS"; set +a
  run "setup answers ($install_target, $(basename "$ANSWERS"))" "$install_target"
  ((fails == 0)); exit
fi

run "full_disk plain" full_disk
run "free_space plain" free_space
needs_mklabel=true disk=/dev/nvme0n1 run "free_space mklabel nvme" free_space
defer_provisioning=true run "full_disk deferred" full_disk
defer_provisioning=true run "free_space deferred" free_space
iso_arch=aarch64 kernel_choice=linux-asahi run "full_disk aarch64" full_disk
language=ko keyboard=us keyboard_label=Korean keyboard_input_method=hangul keyboard_xkb_layout=kr:kr104 run "full_disk korean" full_disk
keyboard_input_method= run "empty input method -> none" free_space
disk_size=8589934591 run "odd disk size" full_disk
password='pa"ss\wo$rd `x` ø 😀	tab' username='a_b-c$' run "hostile password" full_disk
password='-neE' run "password -neE" full_disk
password='-n' run "password -n (echo eats it)" full_disk
password='' run "empty password" full_disk
timezone='America/Argentina/Buenos_Aires' hostname=omarchy run "long timezone" free_space

echo "$((n - fails))/$n identical"
((fails == 0))
