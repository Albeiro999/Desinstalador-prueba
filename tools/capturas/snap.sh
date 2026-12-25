#!/bin/bash
# uso: snap.sh VISTA SALIDA.png [SEGUNDOS] [PROGRAMA] [LANG] [MX] [MY] [ANCHO] [ALTO]
# SCALE=2 para capturas nítidas; CLICK=1 hace clic en (MX,MY); KEYS="ctrl+f F5" manda teclas.
S=/tmp/claude-0/s/386628524549/scratchpad
export RAIZ_SCREENSHOT_VIEW=$1 RAIZ_SCREENSHOT_PROGRAM=${4:-Firefox} LANG=${5:-es_ES.UTF-8} LIBGL_ALWAYS_SOFTWARE=1
export XDG_CONFIG_HOME=${CFG:-$S/cfg-dark} SCALE=${SCALE:-1}
export WINIT_X11_SCALE_FACTOR=$SCALE
export OUT=$2 T=${3:-5} MX=${6:-1590} MY=${7:-990} W=${8:-1240} H=${9:-800} BIN=${BIN:-/home/user/raiz/target-gui/debug/raiz} EXTRA="${EXTRA:-}" KEYS="${KEYS:-}" CLICKS="${CLICKS:-}"
xvfb-run -a -s "-screen 0 $((1600*SCALE))x$((1000*SCALE))x24" bash -c '
  at() { xdotool mousemove $(($1*SCALE)) $(($2*SCALE)); }
  $BIN --demo $EXTRA & pid=$!
  sleep 0.8; at 1590 990
  w=$(xdotool search --onlyvisible --name Ra 2>/dev/null | head -1); [ -n "$w" ] && xdotool windowsize $w $((W*SCALE)) $((H*SCALE)) windowmove $w 0 0 windowfocus $w
  sleep $(python3 -c "print(max(0.1,$T-1.4))")
  for k in $KEYS; do xdotool key $k; sleep 0.15; done
  if [ "$MX" != 1590 ]; then at $MX $MY; sleep 0.15; xdotool mousemove_relative 1 1; [ -n "$CLICK" ] && xdotool click 1; fi
  for c in $CLICKS; do at ${c%,*} ${c#*,}; sleep 0.2; xdotool click 1; sleep 0.7; done
  sleep ${AFTER:-0.6}
  import -window root -crop $((W*SCALE))x$((H*SCALE))+0+0 +repage "$OUT"
  kill $pid' >/dev/null 2>&1
