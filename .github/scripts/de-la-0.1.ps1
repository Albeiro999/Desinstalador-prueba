# Lo que guardó la 0.1.2 se ve y se puede devolver con esta versión: hay gente que la tiene instalada.
param([Parameter(Mandatory)][string]$Cli)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $false
$script:mal = $false
function Comprueba($que, $bien) { if ($bien) { Write-Host "OK  $que" } else { Write-Host "::error::$que"; $script:mal = $true } }

$vieja = Join-Path $env:RUNNER_TEMP "raiz-cli-0.1.2.exe"
Invoke-WebRequest "https://github.com/Albeiro999/Desinstalador-prueba/releases/download/v0.1.2/raiz-cli.exe" -OutFile $vieja

# Un programa inventado. Su desinstalador es una copia de reg.exe que solo quita su entrada de la lista.
$nombre = "Raiz Antigua"
$dir = "$env:ProgramFiles\$nombre"
$datos = "$env:APPDATA\$nombre"
$entrada = "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\RaizAntigua"
New-Item -ItemType Directory -Force "$dir\sub", $datos | Out-Null
Copy-Item "$env:SystemRoot\System32\reg.exe" "$dir\quitar.exe"
Set-Content "$dir\sub\programa.txt" "archivo del programa"
Set-Content "$datos\ajustes.ini" "tema=oscuro"
reg add $entrada /v DisplayName /d $nombre /f | Out-Null
reg add $entrada /v InstallLocation /d $dir /f | Out-Null
reg add $entrada /v UninstallString /d "`"$dir\quitar.exe`" delete `"$entrada`" /f" /f | Out-Null
reg add "HKCU\Software\$nombre" /v Tema /d oscuro /f | Out-Null

Write-Host "=== La 0.1.2 lo quita"
& $vieja uninstall $nombre --silent --yes
Comprueba "la 0.1.2 se llevó la carpeta, los datos y los ajustes" (-not (Test-Path $dir) -and -not (Test-Path $datos) -and -not (Test-Path "HKCU:\Software\$nombre"))

Write-Host "=== Esta versión lo encuentra guardado"
$guardado = & $Cli quarantine list --json | ConvertFrom-Json | Where-Object program_name -eq $nombre
Comprueba "sale en lo guardado, entero y sin estropear" ($guardado -and -not $guardado.damaged -and -not $guardado.restored -and $guardado.items.Count -ge 3)
$historial = & $Cli history --json | ConvertFrom-Json | Where-Object name -eq $nombre
Comprueba "sale en el historial" ($null -ne $historial)

Write-Host "=== Y lo devuelve igual"
& $Cli quarantine restore $guardado.id
Comprueba "devolver no da errores" ($LASTEXITCODE -eq 0)
Comprueba "vuelven los archivos" ((Get-Content "$dir\sub\programa.txt" -ErrorAction SilentlyContinue) -eq "archivo del programa" -and (Get-Content "$datos\ajustes.ini" -ErrorAction SilentlyContinue) -eq "tema=oscuro")
Comprueba "vuelven los ajustes del registro" ((Get-ItemProperty "HKCU:\Software\$nombre" -ErrorAction SilentlyContinue).Tema -eq "oscuro")

Remove-Item -Recurse -Force $dir, $datos, "HKCU:\Software\$nombre" -ErrorAction SilentlyContinue
if ($script:mal) { exit 1 }
Write-Host "Todo bien."
exit 0
