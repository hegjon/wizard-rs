#!/bin/bash
# wiz.sh rs|old|gum: the ISO configurator in dry mode from the files extracted out of the
# ISO (or, on the live ISO itself, symlinks to its own), in ./run (it writes
# user_configuration.json/user_credentials.json to the cwd and removes them). rs runs
# bin/omarchy-wizard-rs through bin/wizard, which points it at the extracted i18n and logo;
# old runs the ISO's own /usr/local/bin/omarchy-wizard-rs the same way; gum sets
# OMARCHY_WIZARD=gum.
W=/var/tmp/wizard-rs
mkdir -p "$W/run" && cd "$W/run" || exit 1
export OMARCHY_PATH=/usr/share/omarchy LANG=C.UTF-8 OMARCHY_GREETER_READY_FILE=$W/run/ready
S=$W/iso/usr/share/omarchy-iso; export OMARCHY_ISO_SHARE=$S
export SETUP_FORM=$S/setup-form.sh KMSCON_LIB=$S/kmscon.sh
export DISK_PARTITIONING=$S/disk-partitioning.sh INSTALLER_I18N=$S/i18n.sh SHARED_ESP_PROBE=$S/shared-esp.py
unset OMARCHY_KMSCON
# As the ISO's .automated_script.sh: colour even with stdout piped, and the tty size.
export CLICOLOR_FORCE=1 FORCE_COLOR=1 COLUMNS=$(tput cols) LINES=$(tput lines)
if [[ $1 == gum ]]; then export OMARCHY_WIZARD=gum; else export OMARCHY_WIZARD=$W/bin/wizard; fi
[[ $1 == old ]] && export WIZ_BIN=/usr/local/bin/omarchy-wizard-rs
touch "$W/run/ready"
bash "$W/iso/root/configurator" dry
rc=$?
echo "$(date +%T) $1 EXIT=$rc" >>"$W/wiz.log"
