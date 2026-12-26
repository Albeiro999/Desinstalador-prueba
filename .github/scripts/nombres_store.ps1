# Cómo se llaman las apps que tienen varias entradas en el menú Inicio, o ninguna. Solo para probar.
$ErrorActionPreference = 'Continue'
$inicio = Get-StartApps | Where-Object AppID -match '!'
$grupos = $inicio | Group-Object { ($_.AppID -split '!')[0] }
"--- familias con varias entradas"
foreach ($g in $grupos) { if ($g.Count -gt 1) { "$($g.Name): " + (($g.Group | ForEach-Object { "$($_.Name) [$(($_.AppID -split '!')[1])]" }) -join ' | ') } }
"--- con una"
foreach ($g in $grupos) { if ($g.Count -eq 1) { "$($g.Name): $($g.Group[0].Name) [$(($g.Group[0].AppID -split '!')[1])]" } }
"--- fichas"
foreach ($p in Get-AppxPackage | Where-Object { $_.Name -match 'Photos|Outlook|ZuneMusic|GamingOverlay|GetHelp|Paint|windowscommunicationsapps|Clipchamp|StorePurchase' }) {
  "== $($p.PackageFullName)"
  $x = [xml](Get-Content "$($p.InstallLocation)\AppxManifest.xml" -Raw -Encoding UTF8)
  "   Properties: $($x.Package.Properties.DisplayName) | $($x.Package.Properties.PublisherDisplayName)"
  foreach ($a in $x.Package.Applications.Application) { $v = $a.ChildNodes | Where-Object LocalName -eq 'VisualElements'; "   $($a.Id): $($v.DisplayName) lista=$($v.AppListEntry)" }
}
