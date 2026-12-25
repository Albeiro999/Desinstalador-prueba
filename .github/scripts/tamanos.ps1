param([string]$Cli)
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$t = [Diagnostics.Stopwatch]::StartNew()
$l = & $Cli list --json --all | ConvertFrom-Json
"lista: $($t.Elapsed.TotalSeconds.ToString('0.0')) s, $($l.Count) programas"
'--- lo de la Store'
$l | Where-Object { $_.program.source -eq 'Store' } | ForEach-Object { '{0} | {1} | pieza={2} | {3:N1} MB | {4} | {5}' -f $_.program.name, $_.program.publisher, $_.program.is_runtime, ($_.stats.size_bytes / 1MB), $_.program.display_icon, $_.program.id }
'--- ficha de cada una'
Get-AppxPackage | Where-Object { $_.SignatureKind -in 'Store', 'Developer' -and -not $_.IsFramework } | ForEach-Object {
    $f = Join-Path $_.InstallLocation 'AppxManifest.xml'
    [xml]$x = Get-Content -LiteralPath $f -Raw
    '{0} | {1} | {2} | {3}' -f $_.Name, $x.Package.Properties.DisplayName, $x.Package.Properties.PublisherDisplayName, (($x.Package.Applications.Application | ForEach-Object { "$($_.Id):$($_.VisualElements.AppListEntry)" }) -join ',')
}
'--- quitar Feedback Hub de verdad'
$lugar = (Get-AppxPackage Microsoft.WindowsFeedbackHub).InstallLocation
"está en $lugar"
& $Cli scan 'Feedback Hub' | Out-Host
& $Cli uninstall 'Feedback Hub' --yes | Out-Host
"código $LASTEXITCODE; sigue: $([bool](Get-AppxPackage Microsoft.WindowsFeedbackHub)); su carpeta: $(Test-Path $lugar)"
& $Cli history | Out-Host
