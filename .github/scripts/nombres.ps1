# Cómo se llama cada app de la Store en el menú Inicio, en su ficha y en Raíz.
param([string]$Cli)
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$start = powershell.exe -NoProfile -Command "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | ConvertTo-Json -Compress" | ConvertFrom-Json
$paq = powershell.exe -NoProfile -Command "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-AppxPackage | Select-Object Name,PackageFullName,PackageFamilyName,InstallLocation,IsFramework,NonRemovable,@{n='Firma';e={[string]`$_.SignatureKind}} | ConvertTo-Json -Compress" | ConvertFrom-Json
$raiz = @{}
foreach ($x in (& $Cli list --json --all | ConvertFrom-Json)) { if ($x.program.store) { $raiz[$x.program.store.full_name] = $x.program } }
foreach ($p in $paq | Sort-Object Name) {
  if ($p.IsFramework -or $p.NonRemovable -or $p.Firma -notin "Store", "Developer") { continue }
  $en = @($start | Where-Object { $_.AppID -like "$($p.PackageFamilyName)!*" } | ForEach-Object { "$($_.Name) [$(($_.AppID -split '!')[1])]" })
  $r = $raiz[$p.PackageFullName]
  "== $($p.Name)`n   Raíz:   $($r.name)$(if ($r.is_runtime) { ' (componente)' })`n   Inicio: $($en -join ' | ')"
  try {
    $m = [xml](Get-Content -LiteralPath "$($p.InstallLocation)\AppxManifest.xml" -Raw)
    "   Ficha:  $($m.Package.Properties.DisplayName)"
    foreach ($a in $m.Package.Applications.Application) { "   App:    $($a.Id) $($a.VisualElements.DisplayName) $($a.VisualElements.AppListEntry)" }
  } catch { "   (sin ficha: $_)" }
}
"--- Fuera de la lista:"
$paq | Where-Object { -not $_.IsFramework -and ($_.NonRemovable -or $_.Firma -notin "Store", "Developer") } | ForEach-Object { "   $($_.Name) firma=$($_.Firma) fija=$($_.NonRemovable)" }
