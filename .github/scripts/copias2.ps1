# La forma nueva de quitar una app de la Store, en cuatro situaciones. Solo para probar.
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$WA = 'C:\Program Files\WindowsApps'
function Tam($d) { if (Test-Path -LiteralPath $d) { "$([math]::Round(((Get-ChildItem -LiteralPath $d -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum) / 1MB, 1)) MB" } else { 'no está' } }
function Estado($n) {
  Get-AppxPackage -AllUsers -Name $n | ForEach-Object { "      $($_.PackageFullName) | $($_.PackageUserInformation -join '; ')" }
  Get-ChildItem $WA -Force -Directory -ErrorAction SilentlyContinue | Where-Object Name -like "$n*" | ForEach-Object { "      carpeta $($_.Name) = $(Tam $_.FullName)" }
  "      de fábrica: $([bool](Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n))"
}
$yo = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
# Las dos órdenes que usará Raíz.
$quien = @'
$n = $env:RAIZ_ARG; $f = $n.Substring($n.LastIndexOf('_'));
ConvertTo-Json -Compress @(Get-AppxPackage -AllUsers -Name $n.Split('_')[0] | Where-Object { $_.PackageFamilyName.EndsWith($f) } | ForEach-Object { $_.PackageUserInformation } | Where-Object { [string]$_.InstallState -eq 'Installed' } | ForEach-Object { [string]$_.UserSecurityId.Sid })
'@
$todas = @'
Remove-AppxPackage -Package $env:RAIZ_ARG;
try { $n = $env:RAIZ_ARG; $f = $n.Substring($n.LastIndexOf('_')); Get-AppxPackage -AllUsers -Name $n.Split('_')[0] | Where-Object { $_.PackageFamilyName.EndsWith($f) } | ForEach-Object { Remove-AppxPackage -Package $_.PackageFullName -AllUsers } } catch { 'copia: ' + $_.Exception.Message }
'@
$una = 'Remove-AppxPackage -Package $env:RAIZ_ARG'
function Orden($guion) {
  $g = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; `$ProgressPreference='SilentlyContinue'; `$ErrorActionPreference='Stop'; try { $guion } catch { `$_.Exception.Message; exit 1 }"
  $t = [Diagnostics.Stopwatch]::StartNew()
  $r = powershell.exe -NoProfile -NonInteractive -EncodedCommand ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($g))) 2>$null | Out-String
  "$($r.Trim()) ($([math]::Round($t.Elapsed.TotalSeconds,1)) s, código $LASTEXITCODE)"
}
function Quitar($n) {
  $p = Get-AppxPackage -Name $n
  if (-not $p) { '   no la tengo'; return }
  $env:RAIZ_ARG = $p.PackageFullName
  $q = Orden $quien
  "   la tienen: $q"
  $vivas = @(Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList' | ForEach-Object { $_.PSChildName })
  $otras = @($q | Select-String 'S-1-[0-9-]+' -AllMatches | ForEach-Object { $_.Matches.Value } | Where-Object { $_ -ne $yo -and $vivas -contains $_ })
  "   otras vivas que la tienen: $($otras -join ', ')"
  "   quitar: $(if ($otras) { 'solo la mía ' + (Orden $una) } else { 'del todo ' + (Orden $todas) })"
  "   al momento: $(Tam $p.InstallLocation)"
  Estado $n
  "   ahora la tienen: $(Orden $quien)"
}
Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList' | ForEach-Object { "   perfil $($_.PSChildName) $($_.GetValue('ProfileImagePath')) existe=$(Test-Path $_.GetValue('ProfileImagePath'))" }
switch ($env:CASO) {
  'tal cual' {
    foreach ($n in 'Clipchamp.Clipchamp', 'Microsoft.WindowsCalculator', 'Microsoft.BingWeather') { "=== $n"; Estado $n; Quitar $n }
  }
  'sin la muerta' {
    foreach ($n in 'Clipchamp.Clipchamp', 'Microsoft.WindowsCalculator') {
      "=== $n"; Estado $n
      $p = Get-AppxPackage -AllUsers -Name $n
      $muertas = $p.PackageUserInformation | ForEach-Object { $_.UserSecurityId.Sid } | Where-Object { $_ -ne $yo }
      foreach ($m in $muertas) { try { Remove-AppxPackage -Package $p.PackageFullName -User $m -ErrorAction Stop; "   quitada a $m" } catch { "   no se deja quitar a ${m}: $($_.Exception.Message.Trim())" } }
      Estado $n; Quitar $n
    }
  }
  'otra cuenta' {
    $clave = ConvertTo-SecureString 'Raiz-Prueba-2026!' -AsPlainText -Force
    New-LocalUser -Name otra -Password $clave -AccountNeverExpires | Out-Null
    Add-LocalGroupMember -Group Administrators -Member otra
    $cred = New-Object Management.Automation.PSCredential("$env:COMPUTERNAME\otra", $clave)
    foreach ($n in 'Clipchamp.Clipchamp', 'Microsoft.WindowsCalculator') {
      "=== $n"
      $p = Get-AppxPackage -Name $n
      $orden = "try { Add-AppxPackage -Register '$($p.InstallLocation)\AppxManifest.xml' -DisableDevelopmentMode -ErrorAction Stop; 'registrada' } catch { `$_.Exception.Message }; Get-AppxPackage -Name $n | Out-String"
      Set-Content C:\Users\Public\orden.ps1 $orden -Encoding UTF8
      Start-Process powershell.exe -Credential $cred -WorkingDirectory C:\Users\Public -ArgumentList '-NoProfile -ExecutionPolicy Bypass -Command "& C:\Users\Public\orden.ps1 *> C:\Users\Public\otra.txt"' -Wait
      "   otra dice: $((Get-Content C:\Users\Public\otra.txt -Raw -ErrorAction SilentlyContinue))"
      Estado $n; Quitar $n
    }
    "   perfiles: $((Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList').PSChildName -join ', ')"
  }
  'de la Store' {
    $winget = Join-Path (Get-AppxPackage Microsoft.DesktopAppInstaller).InstallLocation 'winget.exe'; "   $winget $(Test-Path $winget)"
    foreach ($par in @(@('9WZDNCRFHVN5', 'Microsoft.WindowsCalculator'), @('9P1J8S7CCWWT', 'Clipchamp.Clipchamp'))) {
      $id, $n = $par
      "=== $n"; Quitar $n
      $t = [Diagnostics.Stopwatch]::StartNew()
      $r = & $winget install --id $id --source msstore --accept-package-agreements --accept-source-agreements --disable-interactivity 2>&1 | Out-String
      "   winget: $([math]::Round($t.Elapsed.TotalSeconds,1)) s, código $LASTEXITCODE, $(($r -split "`n" | Where-Object { $_.Trim().Length -gt 3 } | Select-Object -Last 2) -join ' / ')"
      Estado $n; Quitar $n
    }
  }
}
