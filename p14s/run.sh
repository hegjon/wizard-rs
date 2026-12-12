#!/bin/bash
# Start kmscon on tty3 with quattro's install/provisioning/kmscon.sh flags (English: CJK SC face,
# us layout, the Tokyo Night palette), running ./session.sh. Start: openvt -c 3 -s -f -- ./run.sh
W=/var/tmp/wizard-rs
{ IFS=, read -r w h </sys/class/graphics/fb0/virtual_size; } 2>/dev/null || { w=1280 h=800; }
size=$((w / 108)); ((h / 58 < size)) && size=$((h / 58)); ((size < 14)) && size=14
export LANG=C.UTF-8
unset LC_ALL COLUMNS LINES
exec kmscon --vt=/dev/tty3 --oneshot --no-reset-env --no-issue --no-mouse --dpms-timeout=0 \
  --font-engine=pango --font-name="JetBrainsMono Nerd Font,Noto Sans Mono CJK SC,monospace" \
  --font-size="$size" --xkb-layout=us --palette=custom \
  --palette-black="26, 27, 38" --palette-red="247, 118, 142" --palette-green="158, 206, 106" \
  --palette-yellow="224, 175, 104" --palette-blue="122, 162, 247" --palette-magenta="187, 154, 247" \
  --palette-cyan="125, 207, 255" --palette-light-grey="169, 177, 214" --palette-dark-grey="65, 72, 104" \
  --palette-light-red="247, 118, 142" --palette-light-green="158, 206, 106" \
  --palette-light-yellow="224, 175, 104" --palette-light-blue="122, 162, 247" \
  --palette-light-magenta="187, 154, 247" --palette-light-cyan="125, 207, 255" \
  --palette-white="192, 202, 245" --palette-foreground="169, 177, 214" --palette-background="26, 27, 38" \
  --login -- "$W/session.sh" >>"$W/kmscon.log" 2>&1
