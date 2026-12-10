#!/bin/bash
# matrix.sh N: stale-text matrix. Blocks: kmscon version x load; inside a block rs and proto alternate, N runs each.
cd /var/tmp/wizard-rust
N=${1:-7}
start_k() {  # start_k LABEL KMSCON_BIN
  pkill -x kmscon; sleep 1.5; chvt 1; sleep 0.5
  KMSCON=$2 OUT=/var/tmp/wizard-rust setsid nohup openvt -c 3 -s -f -- /var/tmp/wizard-rust/run.sh /var/tmp/wizard-rust/session.sh >/dev/null 2>&1 </dev/null &
  sleep 4; echo "$(date +%T) kmscon $1 up: $(pgrep -a kmscon | cut -c1-60) vt=$(fgconsole)" >> matrix.log
}
mark() { echo "$(date +%T) $1 pageflip-failed-total=$(grep -c 'pageflip failed' kmscon.log)" >> matrix.log; }
block() {  # block TAG
  mark "begin $1 sha256sum=$(pgrep -c -x sha256sum) nice=$(ps -o ni= -C sha256sum | sort -u | tr -d ' \n') loadavg=$(cut -d' ' -f1 /proc/loadavg)"
  for i in $(seq $N); do ./kfix.sh $1-rs$i- 1 rs; ./kfix.sh $1-go$i- 1 proto; done
  mark "end $1 loadavg=$(cut -d' ' -f1 /proc/loadavg)"
}
: > kmscon.log
start_k 10.1.0 kmscon
./load.sh on >> matrix.log; sleep 20
block k100-load
start_k 10.1.3 /opt/kmscon-1013/bin/kmscon
block k1013-load
./load.sh off >> matrix.log; sleep 20
block k1013-idle
start_k 10.1.0 kmscon
block k100-idle
pkill -x kmscon; sleep 1; chvt 1
echo "$(date +%T) done" >> matrix.log
