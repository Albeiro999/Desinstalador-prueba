# Qué orden hace que Windows borre de verdad los archivos de una app. Una app por experimento. Solo para probar.
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$WA = 'C:\Program Files\WindowsApps'
$yo = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
function Tam($n) { $b = (Get-ChildItem $WA -Force -Directory | Where-Object Name -like "${n}_*" | ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -Recurse -Force -File -ErrorAction SilentlyContinue } | Measure-Object Length -Sum).Sum; [math]::Round($b / 1MB, 1) }
function Quien($n) { (Get-AppxPackage -AllUsers -Name $n -PackageTypeFilter Main, Bundle | ForEach-Object { $x = $_; "$($x.PackageFullName -replace '^[^_]*_')<$((($x.PackageUserInformation | ForEach-Object { "$($_.UserSecurityId.Sid -replace '^S-1-5-21-3854781658.*','MUERTA' -replace [regex]::Escape($yo),'YO' -replace '^S-1-5-21-550492585.*-(\d+)$','VIVA$1'):$(("$_" -split ': ')[-1])" }) -join ' '))>" }) -join ' ' }
function Haz($que, $b) { $t = [Diagnostics.Stopwatch]::StartNew(); $e = ''; try { & $b } catch { $e = ' FALLO: ' + $_.Exception.Message.Trim().Split("`n")[0] }; "      $que ($([math]::Round($t.Elapsed.TotalSeconds,1)) s)$e" }
function Mia($n) { $p = Get-AppxPackage -Name $n; Remove-AppxPackage -Package $p.PackageFullName -ErrorAction Stop }
function Todas($n) { Get-AppxPackage -AllUsers -Name $n | ForEach-Object { Remove-AppxPackage -Package $_.PackageFullName -AllUsers -ErrorAction Stop } }
function Prueba($n, $titulo, $pasos) {
  if (-not (Get-AppxPackage -Name $n)) { "### $titulo [$n]: no la tengo"; return }
  "### $titulo [$n] $(Tam $n) MB $(Quien $n)"
  foreach ($p in $pasos) { Haz $p.q $p.b; "         -> $(Tam $n) MB $(Quien $n)" }
  Start-Sleep 4; "      4 s después -> $(Tam $n) MB $(Quien $n) | de fábrica: $([bool](Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n))"
}
$pm = $null
try { [void][Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime]; $pm = New-Object Windows.Management.Deployment.PackageManager; Add-Type -AssemblyName System.Runtime.WindowsRuntime } catch { "sin API: $_" }
function Espera($op) { $m = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetGenericArguments().Count -eq 2 -and $_.GetParameters().Count -eq 1 })[0].MakeGenericMethod([Windows.Management.Deployment.DeploymentResult], [Windows.Management.Deployment.DeploymentProgress]); $t = $m.Invoke($null, @($op)); [void]$t.Wait(120000); if ($t.Result.ErrorText) { throw $t.Result.ErrorText } }
$mia = { Mia $n }; $todas = { Todas $n }
Prueba 'Clipchamp.Clipchamp' '1 todas de una' @(@{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.Todos' '2 mía y luego todas' @(@{q='mía'; b=$mia}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.WindowsAlarms' '3 mía, todas y todas otra vez' @(@{q='mía'; b=$mia}, @{q='-AllUsers'; b=$todas}, @{q='-AllUsers otra vez'; b=$todas})
Prueba 'Microsoft.WindowsSoundRecorder' '4 mía, y todas por el paquete entero (bundle)' @(@{q='mía'; b=$mia}, @{q='-AllUsers bundle'; b={ Get-AppxPackage -AllUsers -Name $n -PackageTypeFilter Bundle | ForEach-Object { Remove-AppxPackage -Package $_.PackageFullName -AllUsers -ErrorAction Stop } }})
Prueba 'Microsoft.WindowsFeedbackHub' '5 mía, sin copia de fábrica (API) y todas' @(@{q='mía'; b=$mia}, @{q='API'; b={ Espera ($pm.DeprovisionPackageForAllUsersAsync((Get-AppxPackage -AllUsers -Name $n | Select-Object -First 1).PackageFamilyName)) }}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.ZuneMusic' '6 mía, DISM y todas' @(@{q='mía'; b=$mia}, @{q='DISM'; b={ Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online -AllUsers -ErrorAction Stop | Out-Null }}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.MicrosoftSolitaireCollection' '7 mía, 6 s y todas' @(@{q='mía'; b=$mia}, @{q='espero 6 s'; b={ Start-Sleep 6 }}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.MicrosoftStickyNotes' '8 DISM -AllUsers de una' @(@{q='DISM -AllUsers'; b={ Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online -AllUsers -ErrorAction Stop | Out-Null }})
Prueba 'Microsoft.Paint' '9 mía y DISM -AllUsers' @(@{q='mía'; b=$mia}, @{q='DISM -AllUsers'; b={ Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online -AllUsers -ErrorAction Stop | Out-Null }})
Prueba 'Microsoft.GetHelp' '10 la muerta, y luego todas de una' @(@{q='-User muerta'; b={ $p = Get-AppxPackage -Name $n; Remove-AppxPackage -Package $p.PackageFullName -User ((Get-AppxPackage -AllUsers -Name $n).PackageUserInformation.UserSecurityId.Sid | Where-Object { $_ -ne $yo } | Select-Object -First 1) -ErrorAction Stop }}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.WindowsCamera' '11 sin copia de fábrica (API), la muerta y la mía' @(@{q='API'; b={ Espera ($pm.DeprovisionPackageForAllUsersAsync((Get-AppxPackage -Name $n).PackageFamilyName)) }}, @{q='-User muerta'; b={ $p = Get-AppxPackage -Name $n; Remove-AppxPackage -Package $p.PackageFullName -User ((Get-AppxPackage -AllUsers -Name $n).PackageUserInformation.UserSecurityId.Sid | Where-Object { $_ -ne $yo } | Select-Object -First 1) -ErrorAction Stop }}, @{q='mía'; b=$mia})
# Una cuenta de verdad que la tiene, y yo no: es lo que pasa cuando los permisos los da otra cuenta.
$clave = ConvertTo-SecureString 'Raiz-Prueba-2026!' -AsPlainText -Force
New-LocalUser -Name otra -Password $clave -AccountNeverExpires | Out-Null
$cred = New-Object Management.Automation.PSCredential("$env:COMPUTERNAME\otra", $clave)
$sid = (Get-LocalUser otra).SID.Value
function Otra($n) { $p = Get-AppxPackage -Name $n; Set-Content C:\Users\Public\orden.ps1 "Add-AppxPackage -Register '$($p.InstallLocation)\AppxManifest.xml' -DisableDevelopmentMode"; Start-Process powershell.exe -Credential $cred -WorkingDirectory C:\Users\Public -ArgumentList '-NoProfile -ExecutionPolicy Bypass -File C:\Users\Public\orden.ps1' -Wait }
Prueba 'Microsoft.BingWeather' '12 la tiene otra y yo; quito la mía y la de ella' @(@{q='instalar a otra'; b={ Otra $n }}, @{q='mía'; b=$mia}, @{q='-User otra'; b={ Remove-AppxPackage -Package (Get-AppxPackage -AllUsers -Name $n).PackageFullName -User $sid -ErrorAction Stop }}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.Windows.Photos' '13 la tiene otra y yo no; -AllUsers de una' @(@{q='instalar a otra'; b={ Otra $n }}, @{q='mía'; b=$mia}, @{q='-AllUsers'; b=$todas})
Prueba 'Microsoft.YourPhone' '14 mía, todas, y volver a mirar tras reiniciar el servicio' @(@{q='mía'; b=$mia}, @{q='-AllUsers'; b=$todas}, @{q='reiniciar AppXSvc'; b={ Restart-Service AppXSvc -Force -ErrorAction Stop }}, @{q='-AllUsers'; b=$todas})
"== WindowsApps\Deleted*"
Get-ChildItem $WA -Force -Directory | Where-Object Name -like 'Deleted*' | ForEach-Object { "   $($_.Name): $((Get-ChildItem -LiteralPath $_.FullName -Force | Select-Object -First 20 -ExpandProperty Name) -join ', ')" }
