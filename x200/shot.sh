#!/bin/bash
# shot.sh NAME: grab the scanned-out frame (whatever VT is shown) to shots/NAME.png
mkdir -p /var/tmp/wizard-rust/shots
ffmpeg -nostdin -v error -f kmsgrab -device /dev/dri/card1 -i - -frames:v 1 -vf hwdownload,format=bgr0 -y /var/tmp/wizard-rust/shots/$1.png
