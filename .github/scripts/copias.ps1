# Qué deja Windows de una app de la Store al quitarla, y cómo se quita su copia. Solo para probar.
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
function Tam($d) { if (Test-Path -LiteralPath $d) { [math]::Round(((Get-ChildItem -LiteralPath $d -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum) / 1MB, 1) } else { 'no está' } }
function Carpetas($n) { Get-ChildItem 'C:\Program Files\WindowsApps' -Force -Directory -ErrorAction SilentlyContinue | Where-Object Name -like "$n*" | ForEach-Object { "      carpeta $($_.Name) = $(Tam $_.FullName) MB" } }
function Quien($n) { Get-AppxPackage -AllUsers -Name $n | ForEach-Object { "      $($_.PackageFullName) | $($_.PackageUserInformation -join '; ')" } }
function Crono($que, $b) { $t = [Diagnostics.Stopwatch]::StartNew(); $r = & $b 2>&1 | Out-String; "   $que : $([math]::Round($t.Elapsed.TotalSeconds,1)) s $($r.Trim())" }
"$([Environment]::OSVersion.VersionString) PS $($PSVersionTable.PSVersion) $env:PROCESSOR_ARCHITECTURE yo=$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)"
"== mías"
$mias = Get-AppxPackage | Where-Object { -not $_.IsFramework -and $_.SignatureKind -eq 'Store' }
$mias | ForEach-Object { "   $($_.Name) $($_.Version) quitable=$(-not $_.NonRemovable) paquete=$($_.PackageFullName)" }
"== de fábrica (Get-AppxProvisionedPackage)"
$script:prov = $null
Crono 'listar' { $script:prov = Get-AppxProvisionedPackage -Online }
$prov | ForEach-Object { "   $($_.DisplayName) $($_.Version) $($_.PackageName)" }
"== sin DISM: el registro"
$k = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore'
Get-ChildItem $k -ErrorAction SilentlyContinue | ForEach-Object { "   $($_.PSChildName) hijos=$($_.SubKeyCount)" }
Get-ChildItem "$k\Applications" -ErrorAction SilentlyContinue | Select-Object -First 60 | ForEach-Object { "   app $($_.PSChildName) -> $($_.GetValue('Path'))" }
"== la API de Windows"
Add-Type -AssemblyName System.Runtime.WindowsRuntime -ErrorAction SilentlyContinue
[void][Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime]
$pm = New-Object Windows.Management.Deployment.PackageManager
"   DeprovisionPackageForAllUsersAsync: $([bool]($pm | Get-Member DeprovisionPackageForAllUsersAsync)) FindProvisionedPackages: $([bool]($pm | Get-Member FindProvisionedPackages))"
Crono 'FindProvisionedPackages' { ($pm.FindProvisionedPackages() | ForEach-Object { $_.Id.FullName }) -join ', ' }
$casos = $env:CASOS -split ','
foreach ($c in $casos) {
  $n, $modo = $c -split '='
  "=================== $n ($modo)"
  $p = Get-AppxPackage -Name $n
  if (-not $p) { '   no la tengo'; Quien $n; Carpetas $n; continue }
  "   antes:"; Quien $n; Carpetas $n
  $dir = $p.InstallLocation; $fam = $p.PackageFamilyName; $full = $p.PackageFullName
  if ($modo -eq 'todos') {
    Crono 'Remove-AppxPackage -AllUsers' { Remove-AppxPackage -Package $full -AllUsers }
  } else {
    Crono 'Remove-AppxPackage' { Remove-AppxPackage -Package $full }
  }
  "   después de quitarla: $(Tam $dir) MB"; Quien $n; Carpetas $n
  if ($modo -eq 'dism') {
    Crono 'Remove-AppxProvisionedPackage' { Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online | Out-Null }
  } elseif ($modo -eq 'api') {
    Crono 'DeprovisionPackageForAllUsersAsync' {
      $op = $pm.DeprovisionPackageForAllUsersAsync($fam)
      $m = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetGenericArguments().Count -eq 2 -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperationWithProgress`2' })[0].MakeGenericMethod([Windows.Management.Deployment.DeploymentResult], [Windows.Management.Deployment.DeploymentProgress])
      $t = $m.Invoke($null, @($op)); [void]$t.Wait(120000); "estado=$($t.Status) error=$($t.Result.ErrorText)"
    }
  }
  foreach ($s in 0, 3, 10) { Start-Sleep $s; "   a los $s s más: $(Tam $dir) MB" }
  Quien $n; Carpetas $n
  "   de fábrica todavía: $([bool](Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n))"
  "   Deprovisioned: $(Test-Path "$k\Deprovisioned\$fam")"
}
"== WindowsApps\Deleted*"
Get-ChildItem 'C:\Program Files\WindowsApps' -Force -Directory | Where-Object Name -like 'Deleted*' | ForEach-Object { "   $($_.Name) = $(Tam $_.FullName) MB: $((Get-ChildItem -LiteralPath $_.FullName -Force | Select-Object -First 12 -ExpandProperty Name) -join ', ')" }
