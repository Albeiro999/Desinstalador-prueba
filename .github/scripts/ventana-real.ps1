# Raíz abierta en un Windows de verdad: una foto de cada página y lo que oye un lector de pantalla.
param([string]$Exe, [string]$Salida = "capturas")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public class V { [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y); [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r); [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int a, bool r); public struct R { public int L, T, D, B; } }'
[void][V]::SetProcessDPIAware()
$A = [System.Windows.Automation.AutomationElement]
$All = [System.Windows.Automation.Condition]::TrueCondition
New-Item -ItemType Directory -Force $Salida | Out-Null
try { Set-DisplayResolution -Width 1600 -Height 1000 -Force } catch { Write-Host "sin cambiar la resolución: $_" }
$pantalla = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
Write-Host "pantalla $($pantalla.Width)x$($pantalla.Height), Windows $([Environment]::OSVersion.Version)"

function Foto($p, $nombre) {
  $r = New-Object V+R; [void][V]::GetWindowRect($p.MainWindowHandle, [ref]$r)
  $x = [Math]::Max(0, $r.L - 10); $y = [Math]::Max(0, $r.T - 10)
  $w = $r.D - $r.L + 20; $h = $r.B - $r.T + 20
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
  $bmp.Save("$Salida\$nombre.png"); $g.Dispose(); $bmp.Dispose()
  Write-Host "foto $nombre ${w}x$h"
}
function Abrir($argumentos, $tema, $idioma) {
  New-Item -ItemType Directory -Force "$env:APPDATA\Raiz" | Out-Null
  Set-Content "$env:APPDATA\Raiz\settings.json" "{`"theme`":`"$tema`",`"language`":`"$idioma`",`"check_updates`":false}"
  $p = if ($argumentos) { Start-Process $Exe -ArgumentList $argumentos -PassThru } else { Start-Process $Exe -PassThru }
  for ($i = 0; $i -lt 60 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 250; $p.Refresh() }
  if ($p.MainWindowHandle -eq 0) { throw "no se abre la ventana" }
  [void][V]::MoveWindow($p.MainWindowHandle, 60, 40, 1240, 840, $true)
  [void][V]::SetForegroundWindow($p.MainWindowHandle)
  return $p
}
function Nodos($p) { $A::FromHandle($p.MainWindowHandle).FindAll("Descendants", $All) }
function Pulsar($p, $patron) {
  foreach ($e in Nodos $p) {
    if ($e.Current.Name -match $patron) {
      $b = $e.Current.BoundingRectangle
      if ($b.Width -lt 1) { continue }
      [void][V]::SetCursorPos([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2)); Start-Sleep -Milliseconds 150
      [V]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); [V]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
      return $true
    }
  }
  Write-Host "::warning::no encuentro «$patron»"
  return $false
}
function Oye($p, $cuantos) {
  $n = 0
  foreach ($e in Nodos $p) {
    if (-not $e.Current.Name) { continue }
    Write-Host ("   {0}: {1}" -f $e.Current.ControlType.ProgrammaticName.Substring(12), ($e.Current.Name -replace "\s+", " "))
    if (++$n -ge $cuantos) { break }
  }
}

$p = Abrir $null "light" "es"
Start-Sleep 20
foreach ($pagina in "Inicio", "Programas", "Limpieza", "Arranque", "Historial", "Ajustes") {
  Write-Host "=== $pagina"
  [void](Pulsar $p "^$pagina(,|$)")
  Start-Sleep 5
  Foto $p "real-$pagina"
  Oye $p 45
}
[void](Pulsar $p "^Programas(,|$)"); Start-Sleep 3
[void](Pulsar $p "^Git"); Start-Sleep 3
Foto $p "real-ficha"
Oye $p 200 | Select-Object -Last 40
$p.Refresh(); Write-Host "memoria $([int]($p.WorkingSet64 / 1MB)) MB, privada $([int]($p.PrivateMemorySize64 / 1MB)) MB"
Stop-Process $p; Start-Sleep 2

foreach ($caso in @(@("oscuro-inicio", "dark", "es", "home"), @("claro-asistente", "light", "es", "wizard"), @("oscuro-hecho", "dark", "en", "wizard-done"), @("claro-lote", "light", "es", "batch"))) {
  $env:RAIZ_SCREENSHOT_VIEW = $caso[3]
  $p = Abrir "--demo" $caso[1] $caso[2]
  Start-Sleep 9
  Foto $p $caso[0]
  Stop-Process $p; Start-Sleep 1
}
Get-Content "$env:LOCALAPPDATA\Raiz\raiz.log" -Tail 30
