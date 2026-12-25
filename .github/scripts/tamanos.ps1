param([string]$Cli)
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$t = [Diagnostics.Stopwatch]::StartNew()
$l = & $Cli list --json --all | ConvertFrom-Json
"lista: $($t.Elapsed.TotalSeconds.ToString('0.0')) s, $($l.Count) programas"
$l | Sort-Object { -[double]$_.stats.size_bytes } | Select-Object -First 25 | ForEach-Object { '{0,8:N0} MB  declara {1,8:N0} MB  {2}  [{3}]' -f ($_.stats.size_bytes / 1MB), ($_.program.estimated_size / 1MB), $_.program.name, $_.program.install_location }
'--- Edge'
$l | Where-Object { $_.program.name -match 'Edge' } | ConvertTo-Json -Depth 6
foreach ($d in 'C:\Program Files (x86)\Microsoft', 'C:\Program Files (x86)\Microsoft\Edge', 'C:\Program Files (x86)\Microsoft\Edge\Application') {
    "== $d"
    Get-ChildItem -LiteralPath $d -Force -ErrorAction SilentlyContinue | ForEach-Object {
        $b = if ($_.PSIsContainer) { (Get-ChildItem -LiteralPath $_.FullName -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum } else { $_.Length }
        '{0,8:N0} MB  {1}  {2}' -f ($b / 1MB), $_.Name, $_.LinkType
    }
}
'--- enlaces duros de los archivos grandes de Edge'
Get-ChildItem 'C:\Program Files (x86)\Microsoft\Edge\Application' -Recurse -File -Force -ErrorAction SilentlyContinue | Sort-Object Length -Descending | Select-Object -First 8 | ForEach-Object {
    '{0,8:N0} MB  {1}' -f ($_.Length / 1MB), $_.FullName
    fsutil hardlink list $_.FullName
}
