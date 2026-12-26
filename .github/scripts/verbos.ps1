# ¿Sale una entrada del botón derecho solo en los iconos de los juegos, y no en las webs guardadas?
$ErrorActionPreference = "Stop"
$d = Join-Path $env:PUBLIC "verbos"
New-Item -ItemType Directory -Force $d | Out-Null
$iconos = [ordered]@{
  "Steam" = "steam://rungameid/730"; "Ubisoft" = "uplay://launch/635/0"; "Epic" = "com.epicgames.launcher://apps/x?action=launch&silent=true"
  "Web" = "https://example.com/steam://rungameid/730"; "Archivo" = "file:///C:/Windows/notepad.exe"
}
foreach ($n in $iconos.Keys) { Set-Content -Encoding ascii "$d\$n.url" "[InternetShortcut]`r`nURL=$($iconos[$n])`r`nIconFile=C:\Windows\notepad.exe`r`nIconIndex=0" }
$k = "HKCU:\Software\Classes\InternetShortcut\shell\Raiz"
$steam = 'System.Link.TargetUrl:~<"steam://"'
$pruebas = [ordered]@{
  "sin condición" = $null
  "hay dirección" = 'System.Link.TargetUrl:<>[]'
  "contiene" = 'System.Link.TargetUrl:~="rungameid"'
  "empieza corto" = 'System.Link.TargetUrl:~<"steam"'
  "empieza sin may" = 'System.Link.TargetUrl:$<"steam"'
  "contiene pal" = 'System.Link.TargetUrl:$$"steam"'
  "igual" = 'System.Link.TargetUrl:="steam://rungameid/730"'
  "anfitrión" = 'System.Link.TargetUrlHostName:="rungameid"'
  "ruta destino" = 'System.Link.TargetParsingPath:~<"steam"'
  "nombre" = 'System.ItemNameDisplay:~<"Steam"'
}
foreach ($p in $pruebas.Keys) {
  Remove-Item $k -Recurse -ErrorAction SilentlyContinue
  New-Item -Force "$k\command" | Out-Null
  Set-Item $k "Desinstalar con Raíz"
  Set-Item "$k\command" "`"C:\Windows\notepad.exe`" --target `"%1`""
  if ($pruebas[$p]) { New-ItemProperty $k -Name AppliesTo -Value $pruebas[$p] | Out-Null }
  # Cada prueba en su propio proceso: el Explorador guarda lo que ya sabe.
  $code = "`$f=(New-Object -ComObject Shell.Application).Namespace('$d'); foreach (`$n in '$($iconos.Keys -join "','")') { `$v=@(`$f.ParseName(`$n+'.url').Verbs() | ForEach-Object Name); `$n + '=' + (`$v -like '*con Ra*').Count + ' de ' + `$v.Count }"
  $t = Get-Date
  $r = powershell.exe -NoProfile -Command $code
  "{0,-16} {1}  ({2:N1} s)" -f $p, ($r -join " | "), ((Get-Date) - $t).TotalSeconds
}
$f = (New-Object -ComObject Shell.Application).Namespace($d)
foreach ($q in "System.Link.TargetUrl", "System.Link.TargetUrlHostName", "System.Link.TargetUrlPath", "System.Link.TargetParsingPath", "System.Link.Arguments") { "Steam -> ${q}: " + $f.ParseName("Steam.url").ExtendedProperty($q) }
"lnk y url, tipo: " + (Get-ItemProperty "Registry::HKEY_CLASSES_ROOT\.url").'(default)'
"elegido por el usuario: " + (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.url\UserChoice" -ErrorAction SilentlyContinue).ProgId
Remove-Item $k -Recurse
