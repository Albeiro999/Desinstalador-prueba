#!/bin/bash
# Graba la demo: graba.sh VISTA SALIDA.mkv SEGUNDOS [PROGRAMA] [LANG]; clics con PLAN="seg:x,y …"
S=/tmp/claude-0/s/386628524549/scratchpad
export RAIZ_SCREENSHOT_VIEW=$1 RAIZ_SCREENSHOT_PROGRAM=${4:-Firefox} LANG=${5:-es_ES.UTF-8} LIBGL_ALWAYS_SOFTWARE=1 XDG_CONFIG_HOME=${CFG:-$S/cfg-dark} WINIT_X11_SCALE_FACTOR=${SCALE:-1}
export OUT=$2 T=$3 PLAN="$PLAN" SCALE=${SCALE:-1} W=${W:-1240} H=${H:-800}
xvfb-run -a -s "-screen 0 $((1600*SCALE))x$((1000*SCALE))x24" bash -c '
/home/user/raiz/target-gui/release/raiz --demo >/dev/null 2>&1 & pid=$!
sleep 0.7; w=$(xdotool search --onlyvisible --name Ra | head -1); xdotool windowsize $w $((W*SCALE)) $((H*SCALE)) windowmove $w 0 0 windowfocus $w; xdotool mousemove $((1590*SCALE)) $((990*SCALE)); sleep 0.4
ffmpeg -y -loglevel error -f x11grab -framerate 30 -draw_mouse ${MOUSE:-0} -video_size $((W*SCALE))x$((H*SCALE)) -i $DISPLAY -t $T -c:v libx264 -qp 0 -preset ultrafast "$OUT" & rec=$!
t0=$(date +%s.%N)
for p in $PLAN; do at=${p%%:*}; xy=${p#*:}; d=$(python3 -c "import time;print(max(0,$at-(time.time()-$t0)))"); sleep $d; xdotool mousemove $((${xy%,*}*SCALE)) $((${xy#*,}*SCALE)); sleep 0.12; xdotool click 1; sleep 0.05; xdotool mousemove $((1590*SCALE)) $((990*SCALE)); done
wait $rec; kill $pid'
