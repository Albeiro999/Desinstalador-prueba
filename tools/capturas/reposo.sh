#!/bin/bash
# CPU que gasta cada página quieta: uso reposo.sh VISTA
S=/tmp/claude-0/s/386628524549/scratchpad
export RAIZ_SCREENSHOT_VIEW=$1 RAIZ_SCREENSHOT_PROGRAM=Firefox LANG=es_ES.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 XDG_CONFIG_HOME=$S/cfg-dark V=$1
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
/home/user/raiz/target-gui/debug/raiz --demo >/dev/null 2>&1 & pid=$!
sleep ${WAIT:-14}
a=$(awk "{print \$14+\$15}" /proc/$pid/stat); sleep 6; b=$(awk "{print \$14+\$15}" /proc/$pid/stat)
echo "$V: $(( (b-a)*10 )) ms de CPU en 6 s, $(awk "/RssAnon/{print int(\$2/1024)}" /proc/$pid/status) MB"
kill $pid'
