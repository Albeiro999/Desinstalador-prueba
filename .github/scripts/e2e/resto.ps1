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
$o = RaizJson @("orphans") "orphans"
if ($o) {
  Muestra $o
  # Lo que Raíz da por roto en esta máquina, ¿de verdad no está?
  foreach ($i in @($o.items | Where-Object { $_.selected -and $_.kind -eq "ScheduledTask" })) {
    $nombre = (Donde $i).Substring("Tarea: \".Length)
    foreach ($a in (Get-ScheduledTask -TaskName $nombre).Actions) {
      $exe = [Environment]::ExpandEnvironmentVariables("$($a.Execute)").Trim('"')
      Comprueba (-not (Test-Path -LiteralPath $exe)) "la tarea $nombre apunta a algo que no está: $exe"
    }
  }
  $hay = { param($t) @($o.items | Where-Object { $_.selected -and (Donde $_) -like "*$t*" }).Count -gt 0 }
  Comprueba (& $hay "Run -> RaizFantasma") "orphans marca el Run que no existe"
  Comprueba (& $hay "Raiz Fantasma.lnk") "orphans marca el acceso que no existe"
  Comprueba (-not (@($o.items | Where-Object { (Donde $_) -match "RaizArranque|Raiz Viva" }))) "orphans no propone lo que existe"
  $foto = Foto
  $marcados = @($o.items | Where-Object selected | ForEach-Object { [regex]::Escape((Donde $_).Split(" -> ")[-1].Split('\')[-1]) })
  $r = RaizJson @("orphans", "--remove", "--yes") "orphans --remove --yes"
  if ($r) { CompruebaRegistro $r.record "orphans" }
  Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "RaizFantasma") -eq "(no está)") "el Run roto ya no está"
  Comprueba (-not (Test-Path "$Desktop\Raiz Fantasma.lnk")) "el acceso roto ya no está"
  Comprueba (Test-Path "$Desktop\Raiz Viva.lnk") "el acceso que existe sigue"
  Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "RaizArranque") -ne "(no está)") "el Run que existe sigue"
  if ($marcados) { CompruebaResto $foto (Foto) ($marcados -join "|") "orphans --remove" }
}
Remove-ItemProperty $RunCU -Name RaizArranque -ErrorAction SilentlyContinue
Remove-Item "$Desktop\Raiz Viva.lnk" -ErrorAction SilentlyContinue

Write-Host "`n=================== Limpieza"
# La edad mira creado, escrito y cambiado; el último solo se puede poner con la API.
Add-Type -TypeDefinition @'
using System; using System.IO; using System.Runtime.InteropServices; using Microsoft.Win32.SafeHandles;
public static class Edad {
  [StructLayout(LayoutKind.Sequential)] struct Basic { public long Creation, Access, Write, Change; public uint Attributes; }
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool SetFileInformationByHandle(SafeFileHandle h, int cls, ref Basic info, int size);
  public static void Pon(string path, int days) {
    long t = DateTime.UtcNow.AddDays(-days).ToFileTimeUtc();
    var b = new Basic { Creation = t, Access = t, Write = t, Change = t };
    using (var f = new FileStream(path, FileMode.Open, FileAccess.ReadWrite))
      if (!SetFileInformationByHandle(f.SafeFileHandle, 0, ref b, Marshal.SizeOf(typeof(Basic)))) throw new System.ComponentModel.Win32Exception();
  }
}
'@
$temp = $env:TEMP
$viejo = "$temp\raiz-viejo.bin"; $nuevo = "$temp\raiz-hoy.bin"; $doc = "$temp\raiz-viejo.docx"
foreach ($f in $viejo, $nuevo, $doc) { Archivo $f ("y" * 5000) }
[Edad]::Pon($viejo, 60); [Edad]::Pon($doc, 60)
$c = RaizJson @("clean", "--yes") "clean --yes"
if ($c) {
  foreach ($g in $c.groups) { Write-Host "   $(if ($g.selected) {'[x]'} else {'[ ]'}) $($g.kind): $(@($g.items).Count) elementos, $($g.bytes) bytes" }
  Write-Host "   $($c.outcome | ConvertTo-Json -Compress)"
}
Comprueba (-not (Test-Path $viejo)) "clean borra el archivo viejo de Temp"
Comprueba (Test-Path $nuevo) "clean deja el archivo de hoy"
Comprueba (Test-Path $doc) "clean deja el .docx viejo"

$t = Measure-Command { $null = Raiz @("list", "--json", "--all") }
Write-Host "TIEMPO raiz-cli list --json --all (final): $([int]$t.TotalMilliseconds) ms"
$h = RaizJson @("history") "history"
Comprueba (@($h).Count -gt 0) "history apunta lo hecho"
