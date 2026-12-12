#!/bin/bash
# Runs inside kmscon on tty3: executes command lines written to ./cmd.fifo, logs to ./session.log.
# A stray Ctrl+C after a command ends must not end the session (and kmscon --oneshot with it); a
# trap, unlike ignoring INT, still leaves the commands it runs the default SIGINT.
cd /var/tmp/wizard-rs
trap 'echo "session: SIGINT"' INT
printf '\033[2J\033[Hwizard-rs session ready\n'
while true; do
  read -r line < cmd.fifo || continue
  [[ $line == exit ]] && exit 0
  echo "$(date +%T.%N | cut -c1-12) start $line" >> session.log
  eval "$line"
  rc=$?
  echo "$(date +%T.%N | cut -c1-12) end rc=$rc $line" >> session.log
done
