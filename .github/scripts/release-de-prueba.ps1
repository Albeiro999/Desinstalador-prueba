# Una release sin todos sus archivos no puede ser «la última»: la descarga daría error y Raíz avisaría
# de una versión que no se puede descargar. La deja como versión de prueba, salvo que ya los tenga.
param([switch]$HaFallado)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $false

$release = gh api "repos/$env:GITHUB_REPOSITORY/releases/tags/$env:GITHUB_REF_NAME" | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { Write-Host "No hay release de $env:GITHUB_REF_NAME."; exit 0 }
$tiene = @($release.assets.name)
$faltan = "Raiz-instalador.exe", "Raiz-portable.zip", "SHA256SUMS.txt" | Where-Object { $_ -notin $tiene }
if (-not $faltan) { exit 0 }

gh api -X PATCH "repos/$env:GITHUB_REPOSITORY/releases/$($release.id)" -F prerelease=true --silent
if ($LASTEXITCODE -ne 0) { exit 1 }
if ($HaFallado) {
  Write-Host "::warning::La release $env:GITHUB_REF_NAME se queda como «Pre-release» porque le faltan archivos: $($faltan -join ', '). Si el fallo fue pasajero, pulsa «Re-run all jobs» en esta misma página («Run workflow» solo ensaya). Si no, borra la release y su etiqueta, corrige y publica otra vez."
}
