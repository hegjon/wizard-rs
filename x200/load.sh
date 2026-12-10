#!/bin/bash
# load.sh on|off: the live ISO's background hashing, sha256sum at nice 19 / idle IO, one loop per core
F=/var/tmp/wizard-rust/load.on
if [ "$1" = on ]; then
  touch $F
  for i in $(seq "$(nproc)"); do setsid nohup nice -n 19 ionice -c3 bash -c "while [ -e $F ]; do sha256sum /var/cache/pacman/pkg/* /usr/lib/modules/*/kernel/* >/dev/null 2>&1; find /usr/lib -type f -size +1M -exec sha256sum {} + >/dev/null 2>&1; done" >/dev/null 2>&1 </dev/null & done
  sleep 2; echo "load on: $(pgrep -c -x sha256sum) sha256sum, nice $(ps -o ni= -C sha256sum | sort -u | tr '\n' ' ')"
else
  rm -f $F; pkill -x sha256sum; pkill -f "while \[ -e $F"; sleep 0.5; echo "load off: $(pgrep -c -x sha256sum) sha256sum left"
fi
