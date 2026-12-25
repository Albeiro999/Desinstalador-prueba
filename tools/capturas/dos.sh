#!/bin/bash
# Dos Raíz a la vez bajo Wine: la segunda le pasa el recado a la primera y se cierra.
X=/home/user/raiz/target-win/x86_64-pc-windows-gnu/debug/raiz.exe
W="env -i PATH=$PATH HOME=$HOME WINEPREFIX=/tmp/wp WINEDEBUG=-all DISPLAY=$DISPLAY XAUTHORITY=$XAUTHORITY RAIZ_RENDERER=opengl LIBGL_ALWAYS_SOFTWARE=1 /usr/lib/wine/wine64"
L=$(ls -d /tmp/wp/drive_c/users/*/AppData/Local/Raiz 2>/dev/null | head -1)/raiz.log
[ -f "$L" ] && mv "$L" "$L.antes"
$W $X > /tmp/claude-0/s/386628524549/scratchpad/uno.txt 2>&1 & uno=$!
for i in $(seq 40); do sleep 0.5; grep -q "Interfaz dibujada" "$L" 2>/dev/null && break; done
t=$(date +%s%N); $W $X --target 'C:\windows\notepad.exe'; echo "la segunda sale con $? en $(( ($(date +%s%N)-t)/1000000 )) ms"
sleep 1.5; cat "$L" | cut -c1-220
import -window root /tmp/claude-0/s/386628524549/scratchpad/s1/dos.png
kill $uno; wait $uno 2>/dev/null
