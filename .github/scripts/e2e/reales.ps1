# A-D: programas reales de Chocolatey, con restos añadidos; quitarlos, mirar y devolver.
function Entrada($patron) {
  "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*", "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" |
    ForEach-Object { Get-ItemProperty $_ -ErrorAction SilentlyContinue } | Where-Object { $_.DisplayName -match $patron } | Select-Object -First 1
}

$reales = @(
  @{ n = "Notepad++"; pkg = "notepadplusplus.install"; ver = "8.7.1"; nombre = "^Notepad\+\+"; dir = "$env:ProgramFiles\Notepad++"; exe = "notepad++.exe"; datos = { Archivos "$env:APPDATA\Notepad++" }; recorta = $true; suyo = 'notepad\+\+|NotepadPlusPlus' },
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
    # Las descargas fallan a veces sin motivo: se insiste, cada vez más despacio.
    foreach ($espera in 10, 30, 60, 0) {
      choco install $r.pkg --version $r.ver -y --no-progress --force 2>&1 | Select-Object -Last 8
      if (Entrada $r.nombre) { break }
      Start-Sleep $espera
    }
  } else { Write-Host "ya estaba instalado: $((Entrada $r.nombre).DisplayName)" }
  Write-Host "::endgroup::"
  $e = Entrada $r.nombre
  if ($e -and (Test-Path "$($r.dir)\$($r.exe)")) { $puestos += $r; Write-Host "instalado $($e.DisplayName) | $($e.UninstallString)" }
  else { Write-Host "AVISO: se salta $($r.n), no se pudo instalar" }
}
Comprueba ($puestos.Count -ge 2) "hay al menos dos programas reales instalados ($($puestos.Count))"
# Es el único caso de MSI sin carpeta apuntada: sin él no se prueba.
Comprueba ($puestos.n -contains "PuTTY") "PuTTY está instalado"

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
  # PuTTY solo apunta algo al guardar una sesión.
  if ($n -eq "PuTTY") {
    New-Item -Force "HKCU:\Software\SimonTatham\PuTTY\Sessions\raiz" | Out-Null
    New-ItemProperty "HKCU:\Software\SimonTatham\PuTTY\Sessions\raiz" -Name HostName -Value "example.com" -Force | Out-Null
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
  # Sin algo que comparar, «devuelto igual» no diría nada.
  Comprueba ($antesH.datos -and $antesH.datos -ne "(no está)") "$n tiene datos propios"
  $entrada = Entrada $r.nombre
  if ($n -eq "PuTTY") { Comprueba (-not $entrada.InstallLocation -and $entrada.UninstallString -match "msiexec") "PuTTY sigue siendo un MSI sin InstallLocation" }
  $suyo = $r.suyo + "|" + [regex]::Escape($entrada.PSChildName)
  $foto = Foto

  $ensayo = RaizJson @("uninstall", $n, "--dry-run") "$n ensayo"
  if (-not $ensayo) { continue }
  Muestra $ensayo.report
  $items = @($ensayo.report.items)
  $marca = { param($texto) @($items | Where-Object { $_.selected -and (Donde $_) -like "*$texto*" }).Count -gt 0 }
  # WinSCP trae una carpeta «PuTTY»: con los dos puestos, lo suyo tiene que seguir siendo suyo.
  if ($n -eq "WinSCP") { Comprueba (& $marca "Programs\WinSCP.lnk") "WinSCP marca su acceso del menú Inicio" }
  foreach ($c in @(@("$n acceso.lnk", "el acceso del escritorio"), @("CurrentVersion\Run -> $n", "el valor de Run"), @("Tarea: \$tarea", "la tarea"))) {
    Comprueba (& $marca $c[0]) "$n marca $($c[1])"
  }
  $conLocal = @($items | Where-Object { (Donde $_) -eq $local })
  Comprueba ($conLocal -and $conLocal[0].selected) "$n marca LOCALAPPDATA\$n"
  # La sesión de PuTTY la ha apuntado el usuario: es suya, aunque esté en el registro.
  $sesiones = "HKCU\Software\SimonTatham\PuTTY"
  if ($n -eq "PuTTY") { Comprueba (@($items | Where-Object { (Donde $_) -eq $sesiones -and $_.personal -eq "Servers" -and -not $_.selected }).Count -eq 1) "PuTTY enseña las sesiones guardadas como cosa del usuario" }

  $u = RaizJson @("uninstall", $n, "--yes", "--silent") "$n uninstall --yes --silent"
  if (-not $u) { continue }
  CompruebaRegistro $u.record $n
  Comprueba (-not (Entrada $r.nombre)) "$n sin entrada de desinstalación"
  Comprueba (-not (Test-Path -LiteralPath $r.dir)) "$n sin su carpeta $($r.dir)"
  if (Test-Path -LiteralPath $r.dir) { Get-ChildItem -LiteralPath $r.dir -Recurse -Force | ForEach-Object { Write-Host "   queda $($_.FullName)" } }
  Comprueba (-not (Test-Path -LiteralPath $lnk)) "$n sin el acceso del escritorio"
  Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" $n) -eq "(no está)") "$n sin el valor de Run"
  Comprueba ((HuellaTarea $tarea) -eq "(no está)") "$n sin la tarea"
  Comprueba (-not (Test-Path -LiteralPath $local)) "$n sin LOCALAPPDATA\$n"
  foreach ($l in $u.left_untouched) { Comprueba (Existe $l) "$n deja lo tuyo en su sitio: $l" }
  if ($n -eq "PuTTY") { Comprueba (Test-Path "HKCU:\Software\SimonTatham\PuTTY\Sessions\raiz") "PuTTY deja las sesiones guardadas" }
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
    if ($k -eq "datos" -and $r.recorta) {
      # Sin preguntas, su desinstalador borra él mismo casi todos los ajustes: eso no lo quita Raíz.
      # Lo que dejó tiene que volver igual.
      $antes = $antesH[$k] -split "\|"; $ahora = @($despuesH[$k] -split "\|" | Where-Object { $_ })
      $otros = @($ahora | Where-Object { $antes -cnotcontains $_ })
      Comprueba (-not $otros) "$n devuelto igual: los $($ahora.Count) de $($antes.Count) datos que dejó su desinstalador $($otros -join ', ')"
      continue
    }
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
