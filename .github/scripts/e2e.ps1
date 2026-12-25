# Pruebas del motor con programas de verdad en un Windows de verdad. Instala, quita con raiz-cli
# y comprueba. Cambia mucho el equipo: solo para máquinas de usar y tirar (CI).
# Cada comprobación dice OK o ERROR y no para; CONOCIDO no hace fallar.
param([string]$Cli = "target\release\raiz-cli.exe")
$ErrorActionPreference = "Continue"
if (-not $env:CI) { Write-Host "ERROR: solo se ejecuta en CI (cambia el equipo)"; exit 1 }
$Cli = (Resolve-Path $Cli).Path
[Console]::OutputEncoding = [Text.Encoding]::UTF8

. "$PSScriptRoot\e2e\comun.ps1"
foreach ($parte in "reales", "inventado", "resto") {
  try { . "$PSScriptRoot\e2e\$parte.ps1" }
  catch { Fallo "la parte '$parte' se cortó: $_ ($($_.InvocationInfo.PositionMessage))" }
}

Write-Host "`n=== RESUMEN: $script:NumOk OK, $($script:Errores.Count) ERROR, $($script:Conocidos.Count) CONOCIDO"
$script:Conocidos | ForEach-Object { Write-Host "CONOCIDO $_" }
$script:Errores | ForEach-Object { Write-Host "ERROR $_" }
exit [int]($script:Errores.Count -gt 0)
