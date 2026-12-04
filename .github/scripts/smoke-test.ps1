# Prueba de humo en Windows real: abre raiz.exe de verdad, deja que cargue y comprueba
# que se cierra sola sin errores. Muestra el registro de cada intento.
param([string]$Dir = "target/release")
$ErrorActionPreference = "Stop"
$exe = Join-Path $Dir "raiz.exe"
$cli = Join-Path $Dir "raiz-cli.exe"
$log = Join-Path $env:LOCALAPPDATA "Raiz\raiz.log"
$failed = $false

# El .exe no debe depender del «Visual C++ Redistributable».
foreach ($f in @($exe, $cli)) {
  if (Select-String -Path $f -Pattern "VCRUNTIME140.dll" -SimpleMatch -Quiet) {
    Write-Host "ERROR: $f depende de VCRUNTIME140.dll"; $failed = $true
  }
}

$cases = @(
  @("--demo", "--smoke-test=20"),
  @("--smoke-test=45"),
  @("--renderer=opengl", "--demo", "--smoke-test=15"),
  @("--renderer=software", "--demo", "--smoke-test=15")
)
foreach ($a in $cases) {
  if (Test-Path $log) { Remove-Item $log -Force }
  Write-Host "=== raiz.exe $($a -join ' ')"
  $p = Start-Process -FilePath $exe -ArgumentList $a -PassThru
  $null = $p.Handle  # sin esto, ExitCode puede quedar vacío
  if (-not $p.WaitForExit(180000)) {
    $p.Kill(); Write-Host "ERROR: no terminó en 3 minutos"; $failed = $true
  } elseif ($p.ExitCode -ne 0) {
    Write-Host "ERROR: código de salida $($p.ExitCode)"; $failed = $true
  } else {
    Write-Host "OK"
  }
  if (Test-Path $log) { Get-Content $log } else { Write-Host "(sin registro)"; $failed = $true }
  if ((Test-Path $log) -and -not (Select-String -Path $log -Pattern "Prueba automática superada" -Quiet)) {
    Write-Host "ERROR: la prueba no llegó al final"; $failed = $true
  }
}

Write-Host "=== raiz-cli.exe list (programas reales de este Windows)"
& $cli list
if ($LASTEXITCODE -ne 0) { Write-Host "ERROR: raiz-cli list"; $failed = $true }
Write-Host "=== raiz-cli.exe --demo uninstall firefox --yes"
& $cli --demo uninstall firefox --yes
if ($LASTEXITCODE -ne 0) { Write-Host "ERROR: raiz-cli uninstall"; $failed = $true }

if ($failed) { exit 1 }
