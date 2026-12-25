param([string]$Cli)
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$t = [Diagnostics.Stopwatch]::StartNew()
$l = & $Cli list --json --all | ConvertFrom-Json
"lista: $($t.Elapsed.TotalSeconds.ToString('0.0')) s, $($l.Count) programas"
$l | Sort-Object { $_.program.name } | ForEach-Object { '{0} | {1} | {2} | {3} {4} | {5}' -f $_.program.name, $_.program.publisher, $_.program.version, $_.program.source, $(if ($_.program.is_runtime) { 'componente' }), $_.program.id }
'--- paquetes de la Store que ve Windows'
Get-AppxPackage | Sort-Object Name | ForEach-Object { '{0} | {1} | marco={2} | sistema={3} | recurso={4} | noquitar={5}' -f $_.Name, $_.SignatureKind, $_.IsFramework, ($_.SignatureKind -eq 'System'), $_.IsResourcePackage, $_.NonRemovable }
