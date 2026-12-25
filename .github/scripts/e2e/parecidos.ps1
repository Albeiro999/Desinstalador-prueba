# «Raiz Prueba» y «Raiz Prueba Beta» conviven: quitar una no toca nada de la otra.
# Usa los dos .exe que compila inventado.ps1.
Write-Host "`n=================== Raiz Prueba y Raiz Prueba Beta"
# La carpeta de la primera es la que antes era del fabricante de Uno y Dos: fuera lo que dejaron.
sc.exe delete RaizPruebaUnoSvc | Out-Null
netsh advfirewall firewall delete rule name="Raiz Prueba Uno" | Out-Null
Remove-Item "HKLM:\$un\Raiz Prueba Uno", "HKLM:\$un\Raiz Prueba Dos", "HKLM:\SOFTWARE\Raiz Prueba", "HKCU:\Software\Raiz Prueba", "$env:ProgramFiles\Raiz Prueba", "$env:ProgramData\Raiz Prueba", "$env:APPDATA\Raiz Prueba", "$env:LOCALAPPDATA\Raiz Prueba", "$StartCommon\Raiz Prueba", "$env:CommonProgramFiles\Raiz Prueba" -Recurse -Force -ErrorAction SilentlyContinue
Set-ItemProperty "HKLM:\$envKey" -Name Path -Value $pathOrig -Type ExpandString

$pares = @{ "Raiz Prueba" = "prueba.exe"; "Raiz Prueba Beta" = "beta.exe" }
function Ruta($n) { "$env:ProgramFiles\$n\$($pares[$n])" }
function InstalaPar($n) {
  $dir = "$env:ProgramFiles\$n"; $exe = Ruta $n
  New-Item -ItemType Directory -Force $dir, "$StartCommon\$n" | Out-Null
  Copy-Item "$build\app.exe" $exe -Force; Copy-Item "$build\uninstall.exe" $dir -Force
  Entry $n $dir
  Set-ItemProperty "HKLM:\$un\$n" -Name Publisher -Value "Editorial E2E"
  Acceso "$StartCommon\$n\$n.lnk" $exe; Acceso "$PublicDesktop\$n.lnk" $exe
  New-ItemProperty $RunCU -Name $n -Value "`"$exe`" /bandeja" -Force | Out-Null
  # Sin comillas, que es donde un nombre más largo se confunde.
  New-ItemProperty $RunCU -Name "$n sin comillas" -Value "$exe /bandeja" -Force | Out-Null
  Tarea $n $exe -AlEntrar
  foreach ($d in $env:ProgramData, $env:APPDATA, $env:LOCALAPPDATA) { Archivo "$d\$n\datos.dat" $n }
  foreach ($h in "HKLM", "HKCU") {
    New-Item -Force "${h}:\SOFTWARE\$n" | Out-Null
    New-ItemProperty "${h}:\SOFTWARE\$n" -Name Ruta -Value $dir -Force | Out-Null
  }
  $k = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\$($pares[$n])"
  New-Item -Force $k | Out-Null; Set-Item $k -Value $exe
  $path = [string](Get-Item "HKLM:\$envKey").GetValue("Path", "", "DoNotExpandEnvironmentNames")
  if (($path -split ';') -notcontains $dir) { Set-ItemProperty "HKLM:\$envKey" -Name Path -Value "$path;$dir" -Type ExpandString }
  # netsh no sustituye: añadiría otra igual.
  netsh advfirewall firewall delete rule name="$n" | Out-Null
  netsh advfirewall firewall add rule name="$n" dir=in action=allow program="$exe" | Out-Null
}
function HuellaPar($n) {
  $h = [ordered]@{
    menu = Huella "$StartCommon\$n"; escritorio = Huella "$PublicDesktop\$n.lnk"
    pd = Huella "$env:ProgramData\$n"; ad = Huella "$env:APPDATA\$n"; ld = Huella "$env:LOCALAPPDATA\$n"
    run = HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" $n
    runSinComillas = HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "$n sin comillas"
    tarea = HuellaTarea $n
    hklm = HuellaClave LocalMachine "SOFTWARE\$n"; hkcu = HuellaClave CurrentUser "Software\$n"
    appPaths = HuellaClave LocalMachine "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\$($pares[$n])"
    path = [string](@((Get-Item "HKLM:\$envKey").GetValue("Path", "", "DoNotExpandEnvironmentNames") -split ';') -ceq "$env:ProgramFiles\$n")
    regla = Regla $n
  }
  $h
}
# La carpeta y la entrada van aparte: el desinstalador ya se lleva sus archivos.
function HuellaEntera($n) {
  $h = HuellaPar $n
  $h.dir = Huella "$env:ProgramFiles\$n"
  $h.entrada = HuellaClave LocalMachine "$un\$n"
  $h
}
function CompruebaIgual($antes, $ahora, $que) {
  $mal = @($antes.Keys | Where-Object { $ahora[$_] -cne $antes[$_] })
  foreach ($k in $mal) { Fallo "$que ($k): $($antes[$k]) -> $($ahora[$k])" }
  if (-not $mal) { Bien $que }
}
function QuitaPar($n, $otro) {
  InstalaPar "Raiz Prueba"; InstalaPar "Raiz Prueba Beta"
  Start-Sleep 2
  $mio = HuellaPar $n
  $ajeno = HuellaEntera $otro
  $vacio = @($mio.Keys | Where-Object { $mio[$_] -in "(no está)", "" })
  Comprueba (-not $vacio -and (VeRegla $n) -and (VeRegla $otro)) "$n y $otro quedan instalados $($vacio -join ', ')"
  $foto = Foto
  $reglas = FotoReglas
  $suyas = NombresRegla $n
  $ensayo = RaizJson @("uninstall", $n, "--dry-run") "$n ensayo"
  if ($ensayo) {
    Muestra $ensayo.report
    $suyo = [regex]::Escape((Ruta $otro)) + "|" + [regex]::Escape($otro) + $(if ($otro -eq "Raiz Prueba Beta") { "" } else { "(?! Beta)" })
    $cruzados = @($ensayo.report.items | Where-Object { $_.selected -and (Donde $_) -match $suyo } | ForEach-Object { Donde $_ })
    Comprueba (-not $cruzados) "$n no marca nada de $otro $($cruzados -join ', ')"
  }
  $u = RaizJson @("uninstall", $n, "--yes", "--silent") "$n uninstall"
  if (-not $u) { return }
  CompruebaRegistro $u.record $n
  $queda = HuellaPar $n
  # Las carpetas y claves con su nombre no se tocan: «Beta» no distingue dos programas, así que
  # no se sabe de cuál de los dos son.
  $dudoso = "pd", "ad", "ld", "hklm", "hkcu"
  foreach ($k in $queda.Keys) {
    if ($k -in $dudoso) { Comprueba ($queda[$k] -ceq $mio[$k]) "$n deja lo que no se sabe de quién es: $k" }
    else { Comprueba ($queda[$k] -in "(no está)", "") "$n sin lo suyo: $k" }
  }
  Comprueba (-not (Test-Path "$env:ProgramFiles\$n")) "$n sin su carpeta"
  CompruebaIgual $ajeno (HuellaEntera $otro) "al quitar $n, $otro sigue igual"
  CompruebaOtrasReglas $reglas $suyas "al quitar $n"
  $mio_re = if ($n -eq "Raiz Prueba") { "Raiz Prueba(?! Beta)|prueba\.exe" } else { "Raiz Prueba Beta|beta\.exe" }
  CompruebaResto $foto (Foto) $mio_re $n

  $d = Raiz @("quarantine", "restore", $u.record.id)
  Comprueba ($d.code -eq 0) "$n quarantine restore -> código $($d.code) $($d.err) $($d.out)"
  CompruebaDevuelto $u.record $n "$env:ProgramFiles\$n"
  CompruebaIgual $mio (HuellaPar $n) "$n devuelto igual"
  CompruebaVeRegla $n "$n devuelto"
  CompruebaIgual $ajeno (HuellaEntera $otro) "al devolver $n, $otro sigue igual"
  $del = Raiz @("quarantine", "delete", $u.record.id)
  Comprueba ($del.code -eq 0) "$n quarantine delete $($del.err)"
}

QuitaPar "Raiz Prueba" "Raiz Prueba Beta"
QuitaPar "Raiz Prueba Beta" "Raiz Prueba"
