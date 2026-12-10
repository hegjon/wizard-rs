#!/bin/bash
# Runs inside kmscon on tty3: executes command lines written to ./cmd.fifo, logs to ./session.log.
cd /var/tmp/wizard-rust
printf '\033[2J\033[Hwizard-rust session ready\n'
while true; do
  read -r line < cmd.fifo || continue
  [[ $line == exit ]] && exit 0
  echo "$(date +%T.%N | cut -c1-12) start $line" >> session.log
  eval "$line"
  echo "$(date +%T.%N | cut -c1-12) end rc=$? $line" >> session.log
done
