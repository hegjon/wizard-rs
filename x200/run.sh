#!/bin/bash
# Start kmscon on tty3 the way omarchy's install/provisioning/kmscon.sh starts it on the ISO, running $1
# (default /root/kmscon-rep/rep.sh). Re-check the flags against the current kmscon.sh before use:
#   git -C ~/Work/omarchy show origin/quattro:install/provisioning/kmscon.sh | sed -n '/exec kmscon/,/login --/p'
# Start with: openvt -c 3 -s -f -- /root/kmscon-rep/run.sh [script]
#   KMSCON_EXTRA=--no-drm   test the fbdev fallback
#   KMSCON=/path/kmscon     run a patched build instead of the installed one
#   STRACE=1                log every FAILED ioctl (EBUSY page flips: grep DRM_IOCTL_MODE_ATOMIC) to strace.log
#   OUT=/dir                write kmscon.log and strace.log there instead of next to the script (kmscon-ab-run.sh)
CMD=${1:-/root/kmscon-rep/rep.sh}
DIR=${OUT:-$(dirname "$CMD")}
{ IFS=, read -r w h </sys/class/graphics/fb0/virtual_size; } 2>/dev/null || { w=1280 h=800; }
size=$((w / 108)); ((h / 58 < size)) && size=$((h / 58)); ((size < 14)) && size=14
export LANG=C.UTF-8
unset LC_ALL COLUMNS LINES
wrap=()
[[ -n ${STRACE:-} ]] && wrap=(strace -f -tt -e trace=ioctl -e status=failed -o "$DIR/strace.log")
exec "${wrap[@]}" ${KMSCON:-kmscon} ${KMSCON_EXTRA:-} \
  --vt=/dev/tty3 --oneshot --no-reset-env --no-issue --no-mouse --dpms-timeout=0 \
  --font-engine=pango --font-name="JetBrainsMono Nerd Font,Noto Sans Mono CJK SC,monospace" \
  --font-size="$size" --xkb-layout=us --palette=custom \
  --palette-black="26, 27, 38" --palette-red="247, 118, 142" \
  --login -- "$CMD" >>"$DIR/kmscon.log" 2>&1
