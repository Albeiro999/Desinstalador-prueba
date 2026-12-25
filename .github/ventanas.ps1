$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public class W { [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); }'
$A = [System.Windows.Automation.AutomationElement]
$All = [System.Windows.Automation.Condition]::TrueCondition
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen(0, 0, 0, 0, $bmp.Size)
  $bmp.Save("$PWD\$name.png")
}
function Windows($pattern) {
  $ids = @(Get-Process -Name $pattern -ErrorAction SilentlyContinue).Id
  $A::RootElement.FindAll("Children", $All) | Where-Object { $_.Current.ProcessId -in $ids }
}
# Pulsa el primer botón cuyo nombre encaje en alguna ventana del proceso.
function Press($pattern, $button) {
  for ($i = 0; $i -lt 60; $i++) {
    foreach ($w in @(Windows $pattern)) {
      foreach ($e in $w.FindAll("Descendants", $All)) {
        if ($e.Current.Name -match $button -and $e.Current.ClassName -match "Button") {
          $h = [IntPtr]$e.Current.NativeWindowHandle
          if ($h -ne [IntPtr]::Zero -and $e.Current.IsEnabled) { Write-Host "pulso $($e.Current.Name)"; [void][W]::PostMessage($h, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero); return }
        }
      }
    }
    Start-Sleep -Milliseconds 500
  }
  foreach ($w in @(Windows $pattern)) { $w.FindAll("Descendants", $All) | ForEach-Object { Write-Host "  [$($_.Current.ClassName)] $($_.Current.Name)" } }
  Shot "fallo"
  throw "no encuentro el botón $button"
}
function Texts($pattern) { foreach ($w in @(Windows $pattern)) { Write-Host "ventana: $($w.Current.Name)"; $w.FindAll("Descendants", $All) | ForEach-Object { if ($_.Current.Name) { Write-Host "  $($_.Current.Name)" } } } }

Set-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize" AppsUseLightTheme 0 -Type DWord -Force
$p = Start-Process dist\Raiz-instalador.exe -ArgumentList "/LANG=es" -PassThru
Start-Sleep 6; Shot "1-carpeta"; Texts "Raiz-instalador*"
Press "Raiz-instalador*" "Siguiente"
Start-Sleep 2; Shot "2-tareas"; Texts "Raiz-instalador*"
Press "Raiz-instalador*" "Instalar"
Start-Sleep 8; Shot "3-fin"; Texts "Raiz-instalador*"
# Sin abrir Raíz al terminar.
Get-Process raiz -ErrorAction SilentlyContinue | Stop-Process
foreach ($w in @(Windows "Raiz-instalador*")) {
  foreach ($e in $w.FindAll("Descendants", $All)) {
    $t = $null
    if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$t) -and $t.Current.ToggleState -eq "On") { $t.Toggle() }
  }
}
Press "Raiz-instalador*" "Finalizar"
Start-Sleep 5
Get-Process raiz -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 3

$q = "$env:ProgramData\Raiz\quarantine"
New-Item -ItemType Directory -Force "$q\uno" | Out-Null
Set-Content "$q\uno\solo-lectura.txt" x
Set-ItemProperty "$q\uno\solo-lectura.txt" IsReadOnly $true
$long = "$q\uno\" + ((1..6 | ForEach-Object { "carpeta-con-un-nombre-bastante-largo-$_-xxxxxxxxxx" }) -join "\")
New-Item -ItemType Directory -Force $long | Out-Null
Set-Content "$long\hondo.txt" x
$outside = "$env:TEMP\ajeno-ventanas"
New-Item -ItemType Directory -Force $outside | Out-Null
Set-Content "$outside\no-tocar.txt" x
New-Item -ItemType Junction -Path "$q\uno\enlace" -Target $outside | Out-Null

foreach ($answer in "^(&)?No$", "^(&)?S(í|i)$|Yes") {
  if (-not (Test-Path "$env:ProgramFiles\Raiz\unins000.exe")) {
    Start-Process dist\Raiz-instalador.exe -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/LANG=es" -Wait
  }
  Start-Process "$env:ProgramFiles\Raiz\unins000.exe" -ArgumentList "/LOG=`"$env:TEMP\u.log`""
  Start-Sleep 4; Texts "_*"
  Press "_*" "^(&)?S(í|i)$|Yes"
  Start-Sleep 8; Shot "4-pregunta"; Texts "_*"
  Press "_*" $answer
  Start-Sleep 5; Shot "5-hecho"; Texts "_*"
  Press "_*" "Aceptar|OK"
  Start-Sleep 5
  Write-Host "queda la cuarentena: $(Test-Path $q)"
  if ($answer -eq "^(&)?No$" -and -not (Test-Path "$q\uno\solo-lectura.txt")) { throw "con No se borró lo guardado" }
}
if (Test-Path "$env:ProgramData\Raiz") { Get-ChildItem "$env:ProgramData\Raiz" -Recurse -Force | ForEach-Object FullName; Get-Content "$env:TEMP\u.log" -Tail 30; throw "con Sí quedaron cosas" }
if (-not (Test-Path "$outside\no-tocar.txt")) { throw "se borró lo que había tras el enlace" }
Write-Host "OK ventanas"
