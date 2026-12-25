param([string]$Part)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public class W { [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); }'
$A = [System.Windows.Automation.AutomationElement]
$All = [System.Windows.Automation.Condition]::TrueCondition
New-Item -ItemType Directory -Force capturas | Out-Null
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size)
  $bmp.Save("$PWD\capturas\$name.png"); $g.Dispose(); $bmp.Dispose()
}
function Windows($pattern) {
  $ids = @(Get-Process -Name $pattern -ErrorAction SilentlyContinue).Id
  $A::RootElement.FindAll("Children", $All) | Where-Object { $_.Current.ProcessId -in $ids }
}
function Find($pattern, $button) {
  foreach ($w in @(Windows $pattern)) {
    foreach ($e in $w.FindAll("Descendants", $All)) {
      if ($e.Current.Name -match $button -and $e.Current.ClassName -match "Button" -and $e.Current.IsEnabled -and $e.Current.NativeWindowHandle) { return $e }
    }
  }
}
function Click($e) { [void][W]::PostMessage([IntPtr]$e.Current.NativeWindowHandle, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero) }
function Press($pattern, $button) {
  for ($i = 0; $i -lt 60; $i++) {
    $e = Find $pattern $button
    if ($e) { Click $e; return }
    Start-Sleep -Milliseconds 500
  }
  Texts $pattern; Shot "fallo"
  throw "no encuentro el botón $button"
}
function Texts($pattern) { foreach ($w in @(Windows $pattern)) { Write-Host "ventana: $($w.Current.Name)"; $w.FindAll("Descendants", $All) | ForEach-Object { if ($_.Current.Name) { Write-Host "  [$($_.Current.ClassName)] $($_.Current.Name)" } } } }

$app = "$env:ProgramFiles\Raiz"
$store = "$env:ProgramData\Raiz"
$q = "$store\quarantine"
$iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
$keys = "HKLM:\SOFTWARE\Classes\exefile\shell\Raiz", "HKLM:\SOFTWARE\Classes\lnkfile\shell\Raiz"
function Build($v, $out, $iss = "installer\raiz.iss") { & $iscc /Q "/DAppVersion=$v" "/DBinDir=target\release" "/O$out" $iss; if ($LASTEXITCODE) { throw "ISCC $v" } }
function Run($name, $file, [string[]]$arguments, $seconds = 90) {
  $t = [Diagnostics.Stopwatch]::StartNew()
  $p = Start-Process $file -ArgumentList $arguments -PassThru; $null = $p.Handle
  if ($p.WaitForExit($seconds * 1000)) { Write-Host "$name -> código $($p.ExitCode) en $([int]$t.Elapsed.TotalSeconds) s"; return }
  Write-Host "$name -> COLGADO tras $seconds s"; Shot "colgado-$name"; Texts "Raiz-instalador*"; Texts "_*"
  Get-Process "Raiz-instalador*", "_*" -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 2
}
function State($what) {
  $e = @(Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*" | Where-Object { $_.DisplayName -eq "Raíz" })
  $files = @(Get-ChildItem $app -ErrorAction SilentlyContinue | ForEach-Object Name) -join " "
  Write-Host "  [$what] entradas $($e.Count) versión $($e.DisplayVersion) | menú $((Test-Path $keys[0]), (Test-Path $keys[1])) | $files"
}
$silent = "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"
function Clean {
  Get-Process raiz, raiz-cli -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 1
  if (Test-Path "$app\unins000.exe") { Run "limpiar" "$app\unins000.exe" $silent; Start-Sleep 4 }
}

if ($Part -eq "ventanas") {
  Build "1.0.0" "idioma"
  Start-Process idioma\Raiz-instalador.exe; Start-Sleep 6; Shot "idioma"; Texts "Raiz-instalador*"
  Get-Process "Raiz-instalador*" | Stop-Process -Force; Start-Sleep 2
  # Copia del instalador que se queda un rato en «Instalando» para poder verlo.
  Copy-Item installer\raiz.iss installer\lento.iss
  Add-Content installer\lento.iss "`r`nprocedure CurStepChanged(CurStep: TSetupStep);`r`nbegin`r`n  if CurStep = ssPostInstall then Sleep(7000);`r`nend;" -Encoding utf8
  Build "1.0.0" "dist" "installer\lento.iss"
  $setup = (Resolve-Path dist\Raiz-instalador.exe).Path
  foreach ($theme in "claro", "oscuro") {
    Set-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize" AppsUseLightTheme ([int]($theme -eq "claro")) -Type DWord -Force
    foreach ($lang in "es", "en") {
      $n = "$lang-$theme"
      Write-Host "=== $n"
      Start-Process $setup -ArgumentList "/LANG=$lang"
      Start-Sleep 6; Shot "$n-1-carpeta"
      Press "Raiz-instalador*" "Siguiente|Next"
      Start-Sleep 2; Shot "$n-2-tareas"; Texts "Raiz-instalador*"
      Press "Raiz-instalador*" "Instalar|Install"
      Start-Sleep 3; Shot "$n-3-instalando"; Texts "Raiz-instalador*"
      for ($i = 0; $i -lt 60 -and -not (Find "Raiz-instalador*" "Finalizar|Finish"); $i++) { Start-Sleep 1 }
      Start-Sleep 2; Shot "$n-4-final"; Texts "Raiz-instalador*"
      foreach ($w in @(Windows "Raiz-instalador*")) {
        foreach ($e in $w.FindAll("Descendants", $All)) {
          $t = $null
          if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$t) -and $t.Current.ToggleState -eq "On") { $t.Toggle() }
        }
      }
      Press "Raiz-instalador*" "Finalizar|Finish"
      Start-Sleep 4
      Get-Process raiz -ErrorAction SilentlyContinue | Stop-Process -Force
      # Reinstalar (sin página de carpeta) y desinstalar preguntando.
      New-Item -ItemType Directory -Force "$q\uno" | Out-Null; Set-Content "$q\uno\a.txt" x
      Start-Process "$app\unins000.exe"
      Start-Sleep 4; Shot "$n-0-confirmar"
      Press "_*" "^(&)?S(í|i)$|^(&)?Yes$"
      Start-Sleep 7; Shot "$n-5-pregunta"; Texts "_*"
      Press "_*" "^(&)?S(í|i)$|^(&)?Yes$"
      Start-Sleep 5; Shot "$n-6-hecho"; Texts "_*"
      Press "_*" "Aceptar|OK"
      Start-Sleep 4
      Write-Host "queda $store : $(Test-Path $store)"
    }
  }
}

if ($Part -eq "casos") {
  Build "1.0.0" "dist"
  $setup = (Resolve-Path dist\Raiz-instalador.exe).Path
  Run "instalar" $setup ($silent + "/LANG=es")
  $c = Start-Process "$app\raiz-cli.exe" -PassThru; Start-Sleep 4
  Start-Process "$app\unins000.exe"; Start-Sleep 6; Shot "es-cli-desinstalar"; Texts "_*"
  Press "_*" "^Aceptar$|^OK$"; Start-Sleep 3; Write-Host "sigue la pregunta: $([bool](Find '_*' 'OK|Aceptar'))"
  Press "_*" "Cancel"; Start-Sleep 4; State "cancelado"
  Start-Process "$app\unins000.exe"; Start-Sleep 6
  Stop-Process -Id $c.Id -Force; Start-Sleep 1
  Press "_*" "^Aceptar$|^OK$"; Start-Sleep 4; Texts "_*"
  Press "_*" "^(&)?S(í|i)$|^(&)?Yes$"; Start-Sleep 6; Texts "_*"; Press "_*" "Aceptar|OK"; Start-Sleep 4
  State "tras cerrar raiz-cli"
  Write-Host "=== installer-test"
  Build "0.1.2" "dist"
  pwsh -NoProfile -File .github\scripts\installer-test.ps1 -Setup dist\Raiz-instalador.exe
  if ($LASTEXITCODE) { exit 1 }
}
