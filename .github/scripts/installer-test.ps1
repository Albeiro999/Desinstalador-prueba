# Prueba del instalador en Windows real: instala, comprueba, desinstala y comprueba.
# Borra los datos de Raíz: solo para equipos de usar y tirar (CI).
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = "Stop"
$script:failed = $false

$app = Join-Path $env:ProgramFiles "Raiz"
$exe = Join-Path $app "raiz.exe"
$cli = Join-Path $app "raiz-cli.exe"
$uninstaller = Join-Path $app "unins000.exe"
$store = Join-Path $env:ProgramData "Raiz"
$quarantine = Join-Path $store "quarantine"
$userData = @((Join-Path $env:APPDATA "Raiz"), (Join-Path $env:LOCALAPPDATA "Raiz"))
$shortcuts = @(
  (Join-Path ([Environment]::GetFolderPath("CommonPrograms")) "Raíz.lnk"),
  (Join-Path ([Environment]::GetFolderPath("CommonDesktopDirectory")) "Raíz.lnk")
)
$classes = "Registry::HKEY_LOCAL_MACHINE\Software\Classes"
$menus = @("$classes\exefile\shell\Raiz", "$classes\lnkfile\shell\Raiz")
$parents = @("$classes\exefile\shell", "$classes\lnkfile\shell")
$temp = Join-Path $env:TEMP "raiz-installer-test"

function Check($ok, $what) {
  if ($ok) { Write-Host "OK    $what" } else { Write-Host "ERROR $what"; $script:failed = $true }
}

# Una comprobación que revienta también cuenta como error, y se sigue con las demás.
function Try-Check($what, [scriptblock]$test) {
  try { Check (& $test) $what } catch { Check $false "$what ($_)" }
}

function Run($file, [string[]]$arguments, $seconds = 300) {
  $p = Start-Process -FilePath $file -ArgumentList $arguments -PassThru
  $null = $p.Handle  # sin esto, ExitCode puede quedar vacío
  if (-not $p.WaitForExit($seconds * 1000)) { taskkill /T /F /PID $p.Id | Out-Null; return "sin terminar" }
  return $p.ExitCode
}

function Entries {
  Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue |
    Where-Object { $_.DisplayName -eq "Raíz" }
}

function Install($step, [string[]]$extra) {
  Write-Host "=== $step"
  $log = Join-Path $temp "$step.log"
  $code = Run $Setup (@("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG=`"$log`"") + $extra)
  Check ($code -eq 0) "instalar: código de salida $code"
  if ($code -ne 0 -and (Test-Path $log)) { Get-Content $log -Tail 40 }
}

function Uninstall($step) {
  Write-Host "=== $step"
  $log = Join-Path $temp "$step.log"
  if (-not (Test-Path $uninstaller)) { Check $false "existe el desinstalador"; return }
  $code = Run $uninstaller @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG=`"$log`"")
  Check ($code -eq 0) "desinstalar: código de salida $code"
  # unins000.exe sigue desde una copia en Temp: se espera a que esa copia termine.
  $limit = (Get-Date).AddMinutes(3)
  do {
    Start-Sleep -Milliseconds 500
    $busy = (Test-Path $uninstaller) -or (Get-Process -Name "_iu*", "_unins*" -ErrorAction SilentlyContinue)
  } while ($busy -and (Get-Date) -lt $limit)
  Check (-not $busy) "el desinstalador terminó"
  if ($script:failed -and (Test-Path $log)) { Get-Content $log -Tail 40 }
}

function Check-Menu($present) {
  foreach ($key in $menus) {
    $name = $key -replace ".*Classes\\", ""
    if (-not $present) { Check (-not (Test-Path $key)) "sin menú en $name"; continue }
    Try-Check "menú en $name`: texto, icono y selección única" {
      $p = Get-ItemProperty $key
      $p.'(default)' -in "Desinstalar con Raíz", "Uninstall with Raíz" -and $p.Icon -eq "`"$exe`",0" -and $p.MultiSelectModel -eq "Single"
    }
    Try-Check "menú en $name`: orden con comillas" {
      (Get-ItemProperty "$key\command").'(default)' -ceq "`"$exe`" --target `"%1`""
    }
  }
}

function Check-Installed {
  $files = @($exe, $cli, (Join-Path $app "LICENSE"), $uninstaller)
  if (Test-Path (Join-Path $PSScriptRoot "..\..\LICENCIAS-DE-TERCEROS.txt")) { $files += Join-Path $app "LICENCIAS-DE-TERCEROS.txt" }
  foreach ($f in $files) { Check (Test-Path $f) "existe $f" }
  $found = @(Entries)
  Check ($found.Count -eq 1) "una sola entrada de desinstalación (hay $($found.Count))"
  Try-Check "entrada: versión igual a la del .exe, editor, carpeta e icono" {
    $e = $found[0]
    $version = (Get-Item $exe).VersionInfo.ProductVersion
    Write-Host "      versión $($e.DisplayVersion) / $version, editor $($e.Publisher), carpeta $($e.InstallLocation)"
    $e.DisplayVersion -eq $version -and $e.Publisher -eq "Raíz" -and $e.InstallLocation.TrimEnd("\") -eq $app -and $e.DisplayIcon -eq $exe
  }
  $shell = New-Object -ComObject WScript.Shell
  foreach ($s in $shortcuts) {
    Try-Check "acceso directo $s" { (Test-Path $s) -and $shell.CreateShortcut($s).TargetPath -eq $exe }
  }
}

# Con Raíz abierta, en silencio no se toca nada y se sale con código 1, sin ventanas que nadie vaya a cerrar.
function Check-Open {
  foreach ($name in "RaizEnMarcha", "Global\RaizEnMarcha") {
    $mutex = New-Object System.Threading.Mutex($false, $name)
    try {
      foreach ($file in $Setup, $uninstaller) {
        $code = Run $file @("/VERYSILENT", "/NORESTART") 60
        Check ($code -eq 1) "con $name, $(Split-Path $file -Leaf) sale con código 1 ($code)"
      }
      Check (Test-Path $exe) "con $name no se ha quitado nada"
    } finally { $mutex.Dispose() }
  }
  # raiz-cli no pone marca. Abierta en su propia consola se queda esperando a que pulsen Enter.
  $open = Start-Process $cli -PassThru
  try {
    Start-Sleep 3
    $code = Run $uninstaller @("/VERYSILENT", "/NORESTART") 60
    Check ($code -eq 1) "con raiz-cli abierta, desinstalar sale con código 1 ($code)"
    Check ((Test-Path $exe) -and (Test-Path $cli)) "con raiz-cli abierta no se ha quitado nada"
  } finally {
    Stop-Process -Id $open.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep 1
  }
}

# El menú nuevo no puede convertirse en lo que pasa al hacer doble clic en un acceso directo.
function Check-DoubleClick {
  Try-Check "un acceso directo se sigue abriendo como siempre" {
    $mark = Join-Path $temp "abierto.txt"
    $link = Join-Path $temp "prueba.lnk"
    Remove-Item $mark -ErrorAction SilentlyContinue
    $s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    $s.TargetPath = $env:ComSpec
    $s.Arguments = "/c echo si > `"$mark`""
    $s.Save()
    Start-Process -FilePath $link -WindowStyle Hidden
    $limit = (Get-Date).AddSeconds(30)
    while (-not (Test-Path $mark) -and (Get-Date) -lt $limit) { Start-Sleep -Milliseconds 300 }
    Test-Path $mark
  }
}

function Check-Gone($parentsBefore) {
  Check (-not (Test-Path $app)) "no queda la carpeta del programa"
  Check (@(Entries).Count -eq 0) "no queda la entrada de desinstalación"
  foreach ($s in $shortcuts) { Check (-not (Test-Path $s)) "no queda $s" }
  Check-Menu $false
  for ($i = 0; $i -lt $parents.Count; $i++) {
    Check ($parentsBefore[$i] -or -not (Test-Path $parents[$i])) "no queda una clave vacía nuestra en $($parents[$i] -replace '.*Classes\\', '')"
  }
  foreach ($d in $userData) { Check (-not (Test-Path $d)) "no queda $d" }
}

$Setup = (Resolve-Path $Setup).Path
if ((Test-Path $app) -or (Get-ChildItem $quarantine -Force -ErrorAction SilentlyContinue)) {
  Write-Host "ERROR Raíz ya está instalado o tiene cosas guardadas: esta prueba las borraría."
  exit 1
}
New-Item -ItemType Directory -Force $temp | Out-Null
$parentsBefore = @($parents | ForEach-Object { Test-Path $_ })

Install "instalar" @()
Check-Installed
Check-Menu $true
Check-DoubleClick
Try-Check "raiz.exe --smoke-test=15" { (Run $exe @("--smoke-test=15") 180) -eq 0 }
Try-Check "raiz-cli.exe list ve a Raíz" {
  [Console]::OutputEncoding = [Text.Encoding]::UTF8
  $json = & $cli list --json
  $LASTEXITCODE -eq 0 -and (($json -join "`n" | ConvertFrom-Json).program.name -contains "Raíz")
}

Check-Open
# Quitado desde los ajustes de Raíz, actualizar no lo vuelve a poner; puesto, lo deja.
Remove-Item $menus -Recurse -ErrorAction SilentlyContinue
Install "reinstalar-quitado-en-ajustes" @()
Check-Menu $false
Install "reinstalar-con-menu" @("/MERGETASKS=`"menu`"")
Install "reinstalar" @()
Check-Installed
Check-Menu $true
Install "reinstalar-sin-menu" @("/MERGETASKS=`"!menu`"")
Check-Menu $false
Install "reinstalar-con-menu" @("/MERGETASKS=`"menu`"")
Check-Menu $true

# Con algo guardado: en silencio se conserva. Los datos de otra cuenta también se borran.
$kept = Join-Path $quarantine "prueba\archivo.txt"
New-Item -ItemType Directory -Force (Split-Path $kept), $userData[0], $userData[1] | Out-Null
Set-Content $kept "guardado"
Set-Content (Join-Path $userData[0] "settings.json") "{}"
$sid = "S-1-5-21-1-2-3-999"
$profileKey = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$sid"
$otherData = Join-Path $temp "otra-cuenta\AppData\Local\Raiz"
New-Item -ItemType Directory -Force $otherData | Out-Null
"raiz.log", "raiz.old.log", "ajeno.txt" | ForEach-Object { Set-Content (Join-Path $otherData $_) "x" }
New-Item -Path $profileKey -Force | Out-Null
Set-ItemProperty $profileKey ProfileImagePath (Join-Path $temp "otra-cuenta")
try { Uninstall "desinstalar-guardando" } finally { Remove-Item $profileKey -Recurse -Force }
Check (Test-Path $kept) "lo guardado por si acaso sigue"
Check ((Get-ChildItem $otherData).Name -eq "ajeno.txt") "de otra cuenta se va lo de Raíz y sigue lo que no lo es"
Check-Gone $parentsBefore

Install "instalar-de-nuevo" @()
Check-Installed
Remove-Item (Join-Path $quarantine "*") -Recurse -Force
# Una ruta de más de 260 letras también se tiene que ir.
$deep = Join-Path $store ((@("carpeta-con-un-nombre-bastante-largo-" + "x" * 30) * 4) -join "\")
New-Item -ItemType Directory -Force $deep | Out-Null
Set-Content (Join-Path $deep "hondo.txt") "x"
# Un enlace dentro de la carpeta de Raíz no puede hacer que se borre lo que hay al otro lado.
$outside = Join-Path $temp "ajeno"
New-Item -ItemType Directory -Force $outside, $quarantine | Out-Null
Set-Content (Join-Path $outside "no-tocar.txt") "ajeno"
New-Item -ItemType Junction -Path (Join-Path $store "enlace") -Target $outside | Out-Null
Uninstall "desinstalar-del-todo"
Check (-not (Test-Path $store)) "no queda $store"
Check (Test-Path (Join-Path $outside "no-tocar.txt")) "lo que había tras un enlace sigue"
Check-Gone $parentsBefore

Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
if ($script:failed) { exit 1 }
exit 0
