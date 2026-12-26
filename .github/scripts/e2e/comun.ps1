# Utilidades: comprobaciones, llamadas a raiz-cli, huellas y fotos del equipo.
$script:NumOk = 0
$script:Errores = [Collections.Generic.List[string]]::new()
$script:ErrFile = Join-Path $env:RUNNER_TEMP "raiz-stderr.txt"
$Desktop = [Environment]::GetFolderPath("Desktop")
$PublicDesktop = [Environment]::GetFolderPath("CommonDesktopDirectory")
$StartCommon = [Environment]::GetFolderPath("CommonPrograms")
$Docs = [Environment]::GetFolderPath("MyDocuments")
$RunCU = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$ApprovedCU = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
$Quarantine = "$env:ProgramData\Raiz\quarantine"
# En algunas máquinas la cuenta aún no tiene la clave Run.
if (-not (Test-Path $RunCU)) { New-Item -Force $RunCU | Out-Null }

function Bien($m) { $script:NumOk++; Write-Host "OK $m" }
function Fallo($m) { $script:Errores.Add($m); Write-Host "ERROR $m" }
function Comprueba($cond, $m) { if ($cond) { Bien $m } else { Fallo $m } }

function Raiz([string[]]$orden) {
  $out = & $Cli --lang es @orden 2>$script:ErrFile
  $code = $LASTEXITCODE
  $err = Get-Content $script:ErrFile -Raw -ErrorAction SilentlyContinue
  [pscustomobject]@{ code = $code; out = ($out -join "`n"); err = "$err" }
}
# Llama con --json y devuelve el objeto; si falla, lo dice y devuelve $null.
function RaizJson([string[]]$orden, [string]$que) {
  $r = Raiz ($orden + "--json")
  if ($r.code -ne 0) { Fallo "$que -> código $($r.code): $($r.err) $($r.out)"; return $null }
  try { $j = $r.out | ConvertFrom-Json -Depth 40 } catch { Fallo "$que -> no es JSON: $($r.out)"; return $null }
  Bien "$que -> código 0"
  return $j
}

# Texto de la ubicación de un resto del informe (como `Target::location`).
function Donde($item) {
  $p = @($item.target.PSObject.Properties)[0]; $v = $p.Value
  $h = @{ LocalMachine = "HKLM"; CurrentUser = "HKCU" }
  $hive = if ($v.hive) { if ($h[$v.hive]) { $h[$v.hive] } else { $v.hive } }
  switch ($p.Name) {
    "Path" { $v.path }
    "DirIfEmpty" { $v.path }
    "RegKey" { "$hive\$($v.path)" }
    "KeyIfEmpty" { "$hive\$($v.path)" }
    "RegValue" { "$hive\$($v.path) -> $($v.name)" }
    "PathEntry" { "$hive\$($v.path) -> PATH -> $($v.entry)" }
    "Service" { "Servicio: $($v.name)" }
    "Task" { "Tarea: $($v.name)" }
  }
}
function Muestra($report) {
  foreach ($i in $report.items) {
    $m = if ($i.selected) { "[x]" } else { "[ ]" }
    $mine = if ($i.personal) { " (tuyo: $($i.personal))" } else { "" }
    Write-Host "   $m $($i.confidence) $($i.kind) $(Donde $i)$mine"
  }
  foreach ($x in $report.excluded) { Write-Host "   [-] $($x.location) $($x.reason | ConvertTo-Json -Compress)" }
}

# Huella de un archivo o de todo lo que hay en una carpeta, sin entrar en uniones.
function Huella($path) {
  if (-not (Test-Path -LiteralPath $path)) { return "(no está)" }
  $item = Get-Item -LiteralPath $path -Force
  if ($item.LinkType) { return "enlace $($item.LinkType) -> $($item.Target)" }
  if (-not $item.PSIsContainer) { return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash }
  (Get-ChildItem -LiteralPath $path -Force | Sort-Object Name | ForEach-Object { "$($_.Name)=$(Huella $_.FullName)" }) -join ";"
}
# Los archivos de una carpeta, uno por uno: «ruta=huella».
function Archivos($dir) {
  @(Get-ChildItem -LiteralPath $dir -Recurse -File -Force -ErrorAction SilentlyContinue | Sort-Object FullName |
    ForEach-Object { "$($_.FullName.Substring($dir.Length + 1))=$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash)" }) -join "|"
}
# Valores de una clave con su tipo, y los de sus subclaves. $hive: LocalMachine o CurrentUser.
function HuellaClave($hive, $path) {
  $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, "Registry64").OpenSubKey($path)
  if (-not $k) { return "(no está)" }
  $v = foreach ($n in ($k.GetValueNames() | Sort-Object)) {
    "$n/$($k.GetValueKind($n))=$(@($k.GetValue($n, $null, 'DoNotExpandEnvironmentNames')) -join ',')"
  }
  $s = foreach ($n in ($k.GetSubKeyNames() | Sort-Object)) { "[$n]{$(HuellaClave $hive "$path\$n")}" }
  "$($v -join ';')$($s -join '')"
}
function HuellaValor($hive, $path, $name) {
  $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, "Registry64").OpenSubKey($path)
  if (-not $k -or $k.GetValueNames() -notcontains $name) { return "(no está)" }
  "$($k.GetValueKind($name))=$(@($k.GetValue($name, $null, 'DoNotExpandEnvironmentNames')) -join ',')"
}
function Tarea($name, $exe, [switch]$AlEntrar) {
  $t = if ($AlEntrar) { New-ScheduledTaskTrigger -AtLogOn } else { New-ScheduledTaskTrigger -Daily -At 3am }
  Register-ScheduledTask -TaskName $name -Action (New-ScheduledTaskAction -Execute $exe -Argument "/e2e") -Trigger $t -Force | Out-Null
}
function HuellaTarea($name) {
  if (-not (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue)) { return "(no está)" }
  Export-ScheduledTask -TaskName $name
}

function Acceso($lnk, $target) {
  $s = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
  $s.TargetPath = $target
  $s.Save()
}
function Archivo($path, $text) {
  New-Item -ItemType Directory -Force -Path (Split-Path $path) | Out-Null
  [IO.File]::WriteAllText($path, $text)
}

# ¿Está en el equipo lo que dice una línea del registro de lo guardado?
function Existe($loc) {
  if ($loc -like "Servicio: *") { return Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$($loc.Substring(10))" }
  if ($loc -like "Tarea programada: *") { schtasks /Query /TN $loc.Substring(18) 2>&1 | Out-Null; return $LASTEXITCODE -eq 0 }
  if ($loc -notmatch '^(HKLM|HKCU)\\') { return Test-Path -LiteralPath $loc }
  $hive = if ($Matches[1] -eq "HKLM") { "LocalMachine" } else { "CurrentUser" }
  $p = $loc.Substring(5) -split " $([char]0x2192) "
  $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, "Registry64").OpenSubKey($p[0])
  if (-not $k) { return $false }
  if ($p.Count -eq 1) { return $true }
  if ($p.Count -eq 3) { return @("$($k.GetValue($p[1], '', 'DoNotExpandEnvironmentNames'))" -split ';') -contains $p[2] }
  $name = if ($p[1] -eq "(Predeterminado)") { "" } else { $p[1] }
  return $k.GetValueNames() -contains $name
}
# Después de devolver, todo lo que Raíz guardó tiene que estar otra vez. Sin copia solo puede
# estar lo que el desinstalador aún borraba por su cuenta, dentro de su carpeta ($dir).
function CompruebaDevuelto($record, $que, $dir) {
  # Tras devolver quedan «Restored» (o «Done» lo que no tenía copia); lo que no se pudo quitar no cuenta.
  $hechos = @((Get-Content "$Quarantine\$($record.id)\manifest.json" -Raw | ConvertFrom-Json -Depth 40).entries | Where-Object { $_.status -in "Done", "Restored" -or $_.status.RestoreFailed })
  $mal = 0
  foreach ($i in $hechos) {
    if ($i.backup.type -eq "none") {
      if (-not $dir -or -not $i.location.StartsWith($dir, "OrdinalIgnoreCase")) { Fallo "$que dio por quitado sin copia: $($i.location)"; $mal++ }
    } elseif (-not (Existe $i.location)) { Fallo "$que no devolvió $($i.location)"; $mal++ }
  }
  if ($hechos -and -not $mal) { Bien "$que devolvió los $($hechos.Count) restos" } elseif (-not $hechos) { Fallo "$que no guardó nada" }
}

# Reglas del cortafuegos tal como están en el registro: nombre del valor -> datos.
$FwKey = "SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules"
function Reglas {
  $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey("LocalMachine", "Registry64").OpenSubKey($FwKey)
  $r = @{}
  foreach ($n in $k.GetValueNames()) { $r[$n] = "$($k.GetValueKind($n))=$($k.GetValue($n))" }
  $r
}
function NombresRegla($nombre) { $r = Reglas; @($r.Keys | Where-Object { $r[$_] -like "*|Name=$nombre|*" } | Sort-Object) }
function Regla($nombre) {
  $r = Reglas
  $v = @(NombresRegla $nombre | ForEach-Object { "$_ $($r[$_])" })
  if ($v) { $v -join ";" } else { "(no está)" }
}
# Lo que ve el propio Windows, que no lee el registro cada vez.
function VeRegla($nombre) { [bool](Get-NetFirewallRule -DisplayName $nombre -ErrorAction SilentlyContinue) }
# Informa de lo que está aplicando ahora mismo el cortafuegos, que puede no ser lo guardado.
function DiceReglaEnMarcha($nombre, $cuando) {
  $v = [bool](Get-NetFirewallRule -PolicyStore ActiveStore -DisplayName $nombre -ErrorAction SilentlyContinue)
  Write-Host "INFO ${cuando}: el cortafuegos en marcha $(if ($v) { 'aplica' } else { 'no aplica' }) la regla $nombre"
}
function CompruebaVeRegla($nombre, $que) {
  DiceReglaEnMarcha $nombre $que
  if (-not (VeRegla $nombre)) {
    try { Restart-Service mpssvc -Force -ErrorAction Stop } catch { Write-Host "   no se puede reiniciar el cortafuegos: $_" }
  }
  Comprueba (VeRegla $nombre) "${que}: Get-NetFirewallRule ve la regla $nombre"
}
function FotoReglas { @{ registro = Reglas; windows = @(Get-NetFirewallRule | ForEach-Object Name) } }
# Las reglas que no son $quitadas siguen igual, para el registro y para Windows.
function CompruebaOtrasReglas($antes, [string[]]$quitadas, $que) {
  $ahora = FotoReglas
  $mal = @($antes.registro.Keys | Where-Object { $quitadas -notcontains $_ -and $ahora.registro[$_] -cne $antes.registro[$_] })
  $mal += @($antes.windows | Where-Object { $quitadas -notcontains $_ -and $ahora.windows -notcontains $_ })
  Comprueba (-not $mal) "${que}: las demás reglas del cortafuegos siguen igual $(($mal | Select-Object -First 5) -join ', ')"
}

# Lo que hay en el equipo y no debería cambiar al quitar un programa.
function Foto {
  $f = [ordered]@{}
  $list = RaizJson @("list", "--all") "raiz-cli list --all"
  $f.programas = @($list | ForEach-Object { "$($_.program.id) | $($_.program.name)" })
  $dirs = $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:CommonProgramFiles, $env:ProgramData, $env:APPDATA, $env:LOCALAPPDATA
  $f.carpetas = @($dirs | ForEach-Object { Get-ChildItem -LiteralPath $_ -Directory -Force -ErrorAction SilentlyContinue } | ForEach-Object FullName)
  $keys = "HKLM:\SOFTWARE", "HKLM:\SOFTWARE\WOW6432Node", "HKCU:\Software",
    "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"
  $f.claves = @($keys | ForEach-Object { Get-ChildItem -LiteralPath $_ -ErrorAction SilentlyContinue } | ForEach-Object Name)
  $f.run = @($RunCU, "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" | ForEach-Object {
    $k = Get-Item -LiteralPath $_; $k.GetValueNames() | ForEach-Object { "$($k.Name) -> $_" } })
  # Windows y los actualizadores de Edge y Chrome crean y quitan lo suyo solos, en cualquier momento.
  $f.tareas = @(Get-ScheduledTask | Where-Object { $_.TaskPath -notlike "\Microsoft\*" -and $_.TaskName -notmatch '^(MicrosoftEdgeUpdate|GoogleUpdate)' } |
    ForEach-Object { "$($_.TaskPath)$($_.TaskName)" })
  # Los servicios de cada usuario (nombre_1a2b3) y los de los actualizadores, igual.
  $f.servicios = @(Get-Service | ForEach-Object Name | Where-Object { $_ -notmatch '_[0-9a-f]{4,}$|^GoogleUpdater' })
  $f.accesos = @($StartCommon, [Environment]::GetFolderPath("Programs"), $Desktop, $PublicDesktop |
    ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -Filter *.lnk -Force -ErrorAction SilentlyContinue } | ForEach-Object FullName)
  $f.path = @(([Environment]::GetEnvironmentVariable("Path", "Machine") -split ';') + ([Environment]::GetEnvironmentVariable("Path", "User") -split ';') | Where-Object { $_ })
  return $f
}
# Después de quitar solo puede faltar lo que encaje con $suyo.
function CompruebaResto($antes, $despues, $suyo, $que) {
  $mal = 0
  foreach ($k in $antes.Keys) {
    foreach ($x in $antes[$k]) {
      if ($despues[$k] -notcontains $x) {
        if ($x -match $suyo) { Write-Host "   falta (suyo) ${k}: $x" } else { Fallo "$que se llevó algo que no es suyo (${k}): $x"; $mal++ }
      }
    }
  }
  if (-not $mal) { Bien "$que no se llevó nada ajeno" }
}
# Estados del registro de cuarentena: todo lo marcado tiene que haberse quitado.
function CompruebaRegistro($record, $que) {
  if (-not $record -or -not $record.id) { Fallo "$que no guardó nada por si acaso"; return }
  $mal = @($record.items | Where-Object { $_.status -ne "Done" -and $_.status -ne "PendingReboot" })
  foreach ($i in $mal) { Fallo "$que no pudo quitar $($i.location): $($i.status | ConvertTo-Json -Compress)" }
  if (-not $mal) { Bien "$que quitó los $(@($record.items).Count) restos marcados" }
}
