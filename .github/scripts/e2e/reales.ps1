# A-D: programas reales de Chocolatey, con restos añadidos; quitarlos, mirar y devolver.
function Entrada($patron) {
  "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*", "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" |
    ForEach-Object { Get-ItemProperty $_ -ErrorAction SilentlyContinue } | Where-Object { $_.DisplayName -match $patron } | Select-Object -First 1
}

$reales = @(
  @{ n = "Notepad++"; pkg = "notepadplusplus.install"; ver = "8.7.1"; nombre = "^Notepad\+\+"; dir = "$env:ProgramFiles\Notepad++"; exe = "notepad++.exe"; datos = { Huella "$env:APPDATA\Notepad++" }; suyo = 'notepad\+\+|NotepadPlusPlus' },
  @{ n = "WinSCP"; pkg = "winscp.install"; ver = "6.3.5"; nombre = "^WinSCP"; dir = "${env:ProgramFiles(x86)}\WinSCP"; exe = "WinSCP.exe"; datos = { (HuellaClave CurrentUser "Software\Martin Prikryl") -replace 'DDExtEnabled/DWord=\d+;?' }; suyo = 'winscp|Martin Prikryl' },
  @{ n = "PuTTY"; pkg = "putty.install"; ver = "0.81.0"; nombre = "^PuTTY"; dir = "$env:ProgramFiles\PuTTY"; exe = "putty.exe"; datos = { HuellaClave CurrentUser "Software\SimonTatham" }; suyo = 'putty|SimonTatham' },
  @{ n = "7-Zip"; pkg = "7zip.install"; ver = "24.8.0"; nombre = "^7-Zip"; dir = "$env:ProgramFiles\7-Zip"; exe = "7zFM.exe"; datos = { HuellaClave CurrentUser "Software\7-Zip" }; suyo = '7-?zip|7zFM' }
)

# Los tipos de archivo y protocolos de Windows que ya había no pueden desaparecer.
$clasesAntes = @(Get-ChildItem -LiteralPath "HKLM:\SOFTWARE\Classes" | ForEach-Object PSChildName)

$puestos = @()
foreach ($r in $reales) {
  Write-Host "::group::instalar $($r.n)"
  if (-not (Entrada $r.nombre)) {
    foreach ($i in 1..3) {
      choco install $r.pkg --version $r.ver -y --no-progress 2>&1 | Select-Object -Last 8
      if (Entrada $r.nombre) { break }
      Start-Sleep 15
    }
  } else { Write-Host "ya estaba instalado: $((Entrada $r.nombre).DisplayName)" }
  Write-Host "::endgroup::"
  $e = Entrada $r.nombre
  if ($e -and (Test-Path "$($r.dir)\$($r.exe)")) { $puestos += $r; Write-Host "instalado $($e.DisplayName) | $($e.UninstallString)" }
  else { Write-Host "AVISO: se salta $($r.n), no se pudo instalar" }
}
Comprueba ($puestos.Count -ge 2) "hay al menos dos programas reales instalados ($($puestos.Count))"

$t = Measure-Command { $null = Raiz @("list", "--json", "--all") }
Write-Host "TIEMPO raiz-cli list --json --all: $([int]$t.TotalMilliseconds) ms"
foreach ($c in @(@("list", "--json"), @("startup", "--json"), @("history", "--json"))) {
  $t = Measure-Command { $null = Raiz $c }
  Write-Host "TIEMPO raiz-cli $($c -join ' '): $([int]$t.TotalMilliseconds) ms"
}

foreach ($r in $puestos) {
  Write-Host "`n=================== $($r.n)"
  $n = $r.n; $exe = "$($r.dir)\$($r.exe)"

  # Que cree lo suyo.
  if ($n -eq "WinSCP") { & "$($r.dir)\WinSCP.com" /command "exit" | Out-Null }
  $p = Start-Process $exe -PassThru
  Start-Sleep 8
  if (-not $p.HasExited) { $null = $p.CloseMainWindow(); Start-Sleep 3 }
  if (-not $p.HasExited) { $p.Kill(); $null = $p.WaitForExit(5000) }
  if ($n -eq "WinSCP" -and -not (Test-Path "HKCU:\Software\Martin Prikryl\WinSCP 2")) {
    New-Item -Force -Path "HKCU:\Software\Martin Prikryl\WinSCP 2\Configuration" | Out-Null
  }
  Write-Host "lo que creó: APPDATA\$n=$(Test-Path "$env:APPDATA\$n") HKCU\Software\Martin Prikryl=$(Test-Path 'HKCU:\Software\Martin Prikryl')"

  # Restos realistas.
  $lnk = "$Desktop\$n acceso.lnk"; Acceso $lnk $exe
  New-ItemProperty -Path $RunCU -Name $n -Value "`"$exe`" /arranque" -Force | Out-Null
  $local = "$env:LOCALAPPDATA\$n"; Archivo "$local\cache\datos.bin" ("x" * 3000); Archivo "$local\ajustes.ini" "[a]`r`nñ=1`r`n"
  $tarea = "$n actualizar"; Tarea $tarea $exe
  Comprueba ((Export-ScheduledTask $tarea) -like "*<Command>$exe</Command>*") "$n tarea de prueba creada"
  $huellas = {
    [ordered]@{
      acceso = Huella $lnk; local = Huella $local; tarea = HuellaTarea $tarea
      run = HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" $n
      datos = & $r.datos
    }
  }
  $antesH = & $huellas
  $entrada = Entrada $r.nombre
  # Sin carpeta apuntada en su entrada, Raíz no puede saber con seguridad qué es suyo.
  $sinCarpeta = -not $entrada.InstallLocation -and -not $entrada.DisplayIcon -and $entrada.UninstallString -match "msiexec"
  $suyo = $r.suyo + "|" + [regex]::Escape($entrada.PSChildName)
  $foto = Foto

  $ensayo = RaizJson @("uninstall", $n, "--dry-run") "$n ensayo"
  if (-not $ensayo) { continue }
  Muestra $ensayo.report
  $items = @($ensayo.report.items)
  $marca = { param($texto) @($items | Where-Object { $_.selected -and (Donde $_) -like "*$texto*" }).Count -gt 0 }
  $seguro = $true
  foreach ($c in @(@("$n acceso.lnk", "el acceso del escritorio"), @("CurrentVersion\Run -> $n", "el valor de Run"), @("Tarea: \$tarea", "la tarea"))) {
    if (& $marca $c[0]) { Bien "$n marca $($c[1])" }
    elseif ($sinCarpeta) { $seguro = $false; Conocido "$n (MSI sin InstallLocation ni icono): no marca $($c[1]) que abre $exe" }
    else { $seguro = $false; Fallo "$n no marca $($c[1])" }
  }
  $conLocal = @($items | Where-Object { (Donde $_) -eq $local })
  if ($conLocal -and $conLocal[0].selected) { Bien "$n marca LOCALAPPDATA\$n" }
  elseif ($sinCarpeta -and $conLocal -and $conLocal[0].confidence -eq "Medium") { Conocido "$n deja LOCALAPPDATA\$n sin marcar (confianza media: el nombre de la carpeta no es exactamente el del programa)" }
  else { Fallo "$n no encuentra LOCALAPPDATA\$n" }

  $u = RaizJson @("uninstall", $n, "--yes", "--silent") "$n uninstall --yes --silent"
  if (-not $u) { continue }
  if ($u.record.id -or -not $sinCarpeta) { CompruebaRegistro $u.record $n }
  Comprueba (-not (Entrada $r.nombre)) "$n sin entrada de desinstalación"
  Comprueba (-not (Test-Path -LiteralPath $r.dir)) "$n sin su carpeta $($r.dir)"
  if (Test-Path -LiteralPath $r.dir) { Get-ChildItem -LiteralPath $r.dir -Recurse -Force | ForEach-Object { Write-Host "   queda $($_.FullName)" } }
  if ($seguro) {
    Comprueba (-not (Test-Path -LiteralPath $lnk)) "$n sin el acceso del escritorio"
    Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" $n) -eq "(no está)") "$n sin el valor de Run"
    Comprueba ((HuellaTarea $tarea) -eq "(no está)") "$n sin la tarea"
  }
  if ($conLocal -and $conLocal[0].selected) { Comprueba (-not (Test-Path -LiteralPath $local)) "$n sin LOCALAPPDATA\$n" }
  foreach ($l in $u.left_untouched) { Comprueba (Test-Path -LiteralPath $l) "$n deja lo tuyo en su sitio: $l" }
  CompruebaResto $foto (Foto) $suyo $n
  $clases = @(Get-ChildItem -LiteralPath "HKLM:\SOFTWARE\Classes" | ForEach-Object PSChildName)
  $faltan = @($clasesAntes | Where-Object { $clases -notcontains $_ })
  Comprueba (-not $faltan) "$n no se llevó clases que ya estaban $($faltan -join ', ')"

  # D: devolver.
  $id = $u.record.id
  if (-not $id) { Write-Host "nada guardado que devolver" } else {
  $d = Raiz @("quarantine", "restore", $id)
  Write-Host $d.out
  Comprueba ($d.code -eq 0) "$n quarantine restore $id -> código $($d.code) $($d.err)"
  CompruebaDevuelto $u.record $n $r.dir
  $despuesH = & $huellas
  foreach ($k in $antesH.Keys) {
    Comprueba ($despuesH[$k] -ceq $antesH[$k]) "$n devuelto igual: $k"
    if ($despuesH[$k] -cne $antesH[$k]) { Write-Host "   antes: $($antesH[$k])`n   ahora: $($despuesH[$k])" }
  }
  $del = Raiz @("quarantine", "delete", $id)
  Comprueba ($del.code -eq 0 -and -not (Test-Path "$Quarantine\$id")) "$n quarantine delete $id $($del.err)"
  }

  Remove-Item -LiteralPath $lnk, $local -Recurse -Force -ErrorAction SilentlyContinue
  Remove-ItemProperty -Path $RunCU -Name $n -ErrorAction SilentlyContinue
  schtasks /Delete /TN $tarea /F 2>$null | Out-Null
}
