#!/bin/bash
# kfix.sh TAG N BIN: N disk->mode->confirm->Esc runs of BIN (rs|proto) in the running kmscon session (tty3).
# Shots per run: confirm, back1 and back2 (0.6 s apart, after Esc), repaint (after chvt 1; chvt 3).
cd /var/tmp/wizard-rust
case $3 in rs) B=./omarchy-wizard-rs ;; proto) B=./omarchy-wizard-proto ;; *) echo "BIN?"; exit 2 ;; esac
for i in $(seq "$2"); do
  t=$1$i
  echo "r=\$($B -i18n ./i18n -lsblk fixtures/two.json -uefi yes -free yes); echo \"$t rc=\$? \$r\" >> result.txt" > cmd.fifo
  sleep 1.5; ./keyinjector enter >/dev/null; sleep 1; ./keyinjector enter >/dev/null; sleep 1; ./shot.sh $t-confirm
  ./keyinjector esc >/dev/null; sleep 1.5; ./shot.sh $t-back1; sleep 0.6; ./shot.sh $t-back2
  chvt 1; sleep 1; chvt 3; sleep 1.5; ./shot.sh $t-repaint; ./keyinjector ctrl+c >/dev/null; sleep 1
done
