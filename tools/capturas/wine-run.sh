#!/bin/sh
exec env -i PATH="$PATH" HOME="$HOME" WINEPREFIX=/tmp/wp WINEDEBUG=-all /usr/lib/wine/wine64 "$@"
