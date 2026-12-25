# F: arranque. G: sobras. H: limpieza.
Write-Host "`n=================== Arranque"
$sys = "$env:ProgramFiles\Raiz Prueba\Dos\dos.exe"
New-ItemProperty $RunCU -Name RaizArranque -Value "`"$sys`"" -Force | Out-Null
Tarea RaizArranqueTarea $sys -AlEntrar

$all = RaizJson @("startup") "startup"
foreach ($nombre in "Run:RaizArranque", "task:\RaizArranqueTarea") {
  $e = @($all | Where-Object { $_.id -like "*$nombre" })
  if ($e.Count -ne 1) { Fallo "startup no lista $nombre"; continue }
  $id = $e[0].id
  Comprueba ($e[0].enabled -and -not $e[0].missing) "startup: $id activada y existe"
  foreach ($accion in "off", "on") {
    $null = RaizJson @("startup", $accion, $id) "startup $accion $id"
    $on = $accion -eq "on"
    if ($nombre -like "Run:*") {
      $b = (Get-ItemProperty $ApprovedCU -ErrorAction SilentlyContinue).RaizArranque
      $bien = $b.Count -eq 12 -and (($b[0] -band 1) -eq 0) -eq $on
      if ($on) { $bien = $bien -and -not ($b[4..11] | Where-Object { $_ }) } else { $bien = $bien -and ($b[4..11] | Where-Object { $_ }) }
      Comprueba $bien "StartupApproved tras $accion ($($b -join ' '))"
      Comprueba ((Get-ItemProperty $RunCU).RaizArranque -eq "`"$sys`"") "el valor de Run sigue tras $accion"
    } else {
      $s = (Get-ScheduledTask -TaskName RaizArranqueTarea).State
      Comprueba (($s -ne "Disabled") -eq $on) "tarea tras $accion está $s"
    }
    $now = @((RaizJson @("startup") "startup") | Where-Object { $_.id -eq $id })
    Comprueba ($now[0].enabled -eq $on) "startup dice enabled=$on para $id"
  }
}
schtasks /Delete /TN RaizArranqueTarea /F | Out-Null

Write-Host "`n=================== Sobras"
$fantasma = "$env:ProgramFiles\RaizFantasma\fantasma.exe"
New-ItemProperty $RunCU -Name RaizFantasma -Value "`"$fantasma`"" -Force | Out-Null
# El acceso se hace cuando el programa existe, como en la vida real; luego se borra el programa.
New-Item -ItemType Directory -Force (Split-Path $fantasma) | Out-Null
Copy-Item $sys $fantasma
Acceso "$Desktop\Raiz Fantasma.lnk" $fantasma
Remove-Item (Split-Path $fantasma) -Recurse -Force
Acceso "$Desktop\Raiz Viva.lnk" $sys
netsh advfirewall firewall add rule name="Raiz Fantasma" dir=in action=allow program="$fantasma" | Out-Null
netsh advfirewall firewall add rule name="Raiz Viva" dir=in action=allow program="$sys" | Out-Null
$muerta = NombresRegla "Raiz Fantasma"
Comprueba ($muerta.Count -eq 1 -and (VeRegla "Raiz Fantasma") -and (VeRegla "Raiz Viva")) "las reglas de prueba del cortafuegos están puestas"
$reglas = FotoReglas
$o = RaizJson @("orphans") "orphans"
if ($o) {
  Muestra $o
  # Lo que Raíz da por roto en esta máquina, ¿de verdad no está?
  $programa = { param($orden) if ([Environment]::ExpandEnvironmentVariables("$orden") -match '^\s*"?(.+?\.(exe|com|bat|cmd|scr))') { $Matches[1] } }
  foreach ($i in @($o.items | Where-Object selected)) {
    $donde = Donde $i
    $apunta = if ($i.kind -eq "FirewallRule") {
      if ($reglas.registro[($donde -split ' -> ')[1]] -match '\|App=([^|]+)') { & $programa $Matches[1] }
    } elseif ($i.kind -eq "ScheduledTask") {
      (Get-ScheduledTask -TaskName $donde.Substring("Tarea: \".Length)).Actions | ForEach-Object { & $programa $_.Execute }
    } elseif ($donde -like "*.lnk") {
      & $programa (New-Object -ComObject WScript.Shell).CreateShortcut($donde).TargetPath
    } elseif ($donde -like "*\Run -> *") {
      $clave, $valor = $donde -split ' -> '
      & $programa (Get-ItemProperty -LiteralPath "Registry::$($clave -replace '^HKLM', 'HKEY_LOCAL_MACHINE' -replace '^HKCU', 'HKEY_CURRENT_USER')").$valor
    } elseif ($donde -like "*\App Paths\*") {
      & $programa (Get-Item -LiteralPath ($donde -replace '^HKLM\\', 'HKLM:\')).GetValue("")
    }
    foreach ($exe in $apunta) { Comprueba (-not (Test-Path -LiteralPath $exe)) "sobra $donde apunta a algo que no está: $exe" }
  }
  $hay = { param($t) @($o.items | Where-Object { $_.selected -and (Donde $_) -like "*$t*" }).Count -gt 0 }
  Comprueba (& $hay "Run -> RaizFantasma") "orphans marca el Run que no existe"
  Comprueba (& $hay "Raiz Fantasma.lnk") "orphans marca el acceso que no existe"
  Comprueba ($muerta -and (& $hay "FirewallRules -> $muerta")) "orphans marca la regla del cortafuegos de un programa que no está"
  $vivas = @("RaizArranque", "Raiz Viva") + (NombresRegla "Raiz Viva")
  Comprueba (-not (@($o.items | Where-Object { $d = Donde $_; $vivas | Where-Object { $d.Contains($_) } }))) "orphans no propone lo que existe"
  # Las reglas rotas que ya hubiera en esta máquina también se quitan.
  $quitadas = @($o.items | Where-Object { $_.selected -and $_.kind -eq "FirewallRule" } | ForEach-Object { ((Donde $_) -split ' -> ')[1] })
  $rotos = {
    "$(HuellaValor CurrentUser 'Software\Microsoft\Windows\CurrentVersion\Run' 'RaizFantasma') | $(Huella "$Desktop\Raiz Fantasma.lnk") | $(Regla 'Raiz Fantasma')"
  }
  $antes = & $rotos
  $foto = Foto
  $marcados = @($o.items | Where-Object selected | ForEach-Object { [regex]::Escape((Donde $_).Split(" -> ")[-1].Split('\')[-1]) })
  $r = RaizJson @("orphans", "--remove", "--yes") "orphans --remove --yes"
  if ($r) { CompruebaRegistro $r.record "orphans" }
  Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "RaizFantasma") -eq "(no está)") "el Run roto ya no está"
  Comprueba (-not (Test-Path "$Desktop\Raiz Fantasma.lnk")) "el acceso roto ya no está"
  Comprueba (Test-Path "$Desktop\Raiz Viva.lnk") "el acceso que existe sigue"
  Comprueba ((Regla "Raiz Fantasma") -eq "(no está)" -and -not (VeRegla "Raiz Fantasma")) "la regla muerta ya no está"
  CompruebaOtrasReglas $reglas $quitadas "orphans --remove"
  Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "RaizArranque") -ne "(no está)") "el Run que existe sigue"
  if ($marcados) { CompruebaResto $foto (Foto) ($marcados -join "|") "orphans --remove" }
  if ($r.record.id) {
    $d = Raiz @("quarantine", "restore", $r.record.id)
    Comprueba ($d.code -eq 0) "orphans quarantine restore -> código $($d.code) $($d.err) $($d.out)"
    CompruebaDevuelto $r.record "orphans"
    CompruebaVeRegla "Raiz Fantasma" "orphans devuelto"
    Comprueba ((& $rotos) -ceq $antes) "orphans devuelve el Run, el acceso y la regla igual que estaban"
  }
}
Remove-ItemProperty $RunCU -Name RaizArranque, RaizFantasma -ErrorAction SilentlyContinue
Remove-Item "$Desktop\Raiz Viva.lnk", "$Desktop\Raiz Fantasma.lnk" -ErrorAction SilentlyContinue
netsh advfirewall firewall delete rule name="Raiz Fantasma" | Out-Null
netsh advfirewall firewall delete rule name="Raiz Viva" | Out-Null

Write-Host "`n=================== Limpieza"
# La edad mira creado, escrito y cambiado; el último solo se puede poner con la API.
Add-Type -TypeDefinition @'
using System; using System.ComponentModel; using System.Runtime.InteropServices; using Microsoft.Win32.SafeHandles;
public static class Edad {
  [StructLayout(LayoutKind.Sequential)] struct Basic { public long Creation, Access, Write, Change; public uint Attributes; }
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool SetFileInformationByHandle(SafeFileHandle h, int cls, ref Basic info, int size);
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sec, uint disposition, uint flags, IntPtr template);
  public static void Pon(string path, int days) {
    long t = DateTime.UtcNow.AddDays(-days).ToFileTimeUtc();
    var b = new Basic { Creation = t, Access = t, Write = t, Change = t };
    // Vale para carpetas, y en una unión cambia la unión y no lo de detrás.
    using (var h = CreateFileW(path, 0x100, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero))
      if (!SetFileInformationByHandle(h, 0, ref b, Marshal.SizeOf(typeof(Basic)))) throw new Win32Exception();
  }
}
'@
$temp = $env:TEMP
$viejo = "$temp\raiz-viejo.bin"; $nuevo = "$temp\raiz-hoy.bin"; $doc = "$temp\raiz-viejo.docx"
foreach ($f in $viejo, $nuevo, $doc) { Archivo $f ("y" * 5000) }
[Edad]::Pon($viejo, 60); [Edad]::Pon($doc, 60)
# Carpetas: una vieja entera (con una unión a documentos), otra con algo de hoy y otra en uso.
$fuera = "$Docs\RaizLimpieza"; Archivo "$fuera\carta.docx" "mi carta"; Archivo "$fuera\foto.bin" "mi foto"; [Edad]::Pon("$fuera\foto.bin", 60)
$vieja = "$temp\raiz-carpeta-vieja"; $mixta = "$temp\raiz-carpeta-mixta"; $uso = "$temp\raiz-carpeta-en-uso"
foreach ($f in "$vieja\sub\a.bin", "$mixta\viejo.bin", "$mixta\sub\hoy.bin", "$uso\abierto.bin", "$uso\libre.bin") { Archivo $f "zzz" }
New-Item -ItemType Junction -Path "$vieja\union" -Target $fuera | Out-Null
foreach ($f in "$vieja\union", "$vieja\sub\a.bin", "$vieja\sub", $vieja, "$mixta\viejo.bin", "$mixta\sub", $mixta, "$uso\abierto.bin", "$uso\libre.bin", $uso) { [Edad]::Pon($f, 60) }
# Las cachés van sin marcar: ni viejas se tocan.
$cache = "$env:LOCALAPPDATA\D3DSCache\raiz-e2e.bin"; Archivo $cache "cache"; [Edad]::Pon($cache, 60)
$antesFuera = Huella $fuera
$abierto = [IO.File]::Open("$uso\abierto.bin", "Open", "Read", "None")
$c = RaizJson @("clean", "--yes") "clean --yes"
if ($c) {
  foreach ($g in $c.groups) { Write-Host "   $(if ($g.selected) {'[x]'} else {'[ ]'}) $($g.kind): $(@($g.items).Count) elementos, $($g.bytes) bytes" }
  Write-Host "   $($c.outcome | ConvertTo-Json -Compress)"
}
Comprueba (-not (Test-Path $viejo)) "clean borra el archivo viejo de Temp"
Comprueba (Test-Path $nuevo) "clean deja el archivo de hoy"
Comprueba (Test-Path $doc) "clean deja el .docx viejo"
$abierto.Close()
Comprueba (-not (Test-Path $vieja)) "clean borra la carpeta vieja de Temp"
Comprueba ((Huella $fuera) -ceq $antesFuera) "clean no sigue la unión: los documentos siguen"
Comprueba ((Test-Path "$mixta\viejo.bin") -and (Test-Path "$mixta\sub\hoy.bin")) "clean deja entera la carpeta con algo de hoy"
Comprueba ((Test-Path "$uso\abierto.bin") -and (Test-Path "$uso\libre.bin")) "clean deja entera la carpeta en uso"
Comprueba (Test-Path $cache) "clean no toca las cachés sin marcar"
$demas = @($c.groups | Where-Object { $_.selected -and $_.kind -notin "UserTemp", "WindowsTemp", "CrashReports", "DriverSetups" })
Comprueba ($c -and -not $demas) "clean solo marca temporales, volcados e instaladores $($demas.kind -join ', ')"

$t = Measure-Command { $null = Raiz @("list", "--json", "--all") }
Write-Host "TIEMPO raiz-cli list --json --all (final): $([int]$t.TotalMilliseconds) ms"
$h = RaizJson @("history") "history"
Comprueba (@($h).Count -gt 0) "history apunta lo hecho"
