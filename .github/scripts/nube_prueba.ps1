# Cómo se ve y qué se puede hacer en una carpeta de OneDrive, y qué hace Raíz con ella.
param([string]$Cli)
$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$csc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$op = "$env:RUNNER_TEMP\nube-op.exe"
& $csc /nologo /platform:x64 /out:$op "$PSScriptRoot\nube_op.cs"
Add-Type -TypeDefinition (Get-Content "$PSScriptRoot\nube.cs" -Raw -Encoding UTF8)
(Get-CimInstance Win32_OperatingSystem).Caption + " " + [Environment]::OSVersion.Version
Get-Service cldflt -ErrorAction SilentlyContinue | Format-List Name, Status
sc.exe query cldflt | Select-String "STATE"
& $op modo
function Avisos { $x = $null; while ([Nube]::Visto.TryDequeue([ref]$x)) { "      [nube] $x" } }

$od = "$env:USERPROFILE\OneDrive"
"OneDrive ya estaba: $(Test-Path $od)"
$desk = "$od\Escritorio"; $docs = "$od\Documentos"
New-Item -ItemType Directory -Force $desk, $docs | Out-Null
[Nube]::Registra($od)

"`n=== 1. Lo básico"
$t = "$od\prueba"; $fuera = "C:\fuera"
New-Item -ItemType Directory -Force "$t\sub", $fuera | Out-Null
foreach ($f in "bajado.txt", "solo-nube.txt", "otro.txt", "sub\dentro.txt", "sub\dentro-nube.txt") { [IO.File]::WriteAllText("$t\$f", "contenido de $f") }
foreach ($x in $od, $t, "$t\sub", "$t\bajado.txt", "$t\otro.txt", "$t\sub\dentro.txt") { [Nube]::Sube($x, $false) }
foreach ($x in "$t\solo-nube.txt", "$t\sub\dentro-nube.txt") { [Nube]::Sube($x, $true) }
foreach ($x in $od, $t, "$t\sub", "$t\bajado.txt", "$t\solo-nube.txt") { & $op mira $x }
foreach ($conectada in $false, $true) {
  "--- OneDrive en marcha: $conectada"
  if ($conectada) { [Nube]::Conecta($od) }
  & $op enlaza "$t\bajado.txt" "$fuera\enlace-$conectada.txt"
  & $op copia "$t\bajado.txt" "$fuera\copia-$conectada.txt"
  & $op mira "$fuera\copia-$conectada.txt"
  & $op mueve "$t\bajado.txt" "$fuera\bajado.txt"; Avisos
  & $op mira "$fuera\bajado.txt"
  & $op lee "$fuera\bajado.txt"
  & $op mueve "$fuera\bajado.txt" "$t\bajado.txt"; Avisos
  & $op mira "$t\bajado.txt"
  & $op mueve "$t\solo-nube.txt" "$fuera\solo-nube.txt"; Avisos
  & $op mira "$fuera\solo-nube.txt"
  & $op lee "$fuera\solo-nube.txt"; Avisos
  & $op mueve "$fuera\solo-nube.txt" "$t\solo-nube.txt"; Avisos
  & $op mira "$t\solo-nube.txt"
  & $op mueve "$t\sub" "$fuera\sub"; Avisos
  & $op mira "$fuera\sub"; & $op mira "$fuera\sub\dentro.txt"; & $op mira "$fuera\sub\dentro-nube.txt"
  & $op lee "$fuera\sub\dentro.txt"
  & $op mueve "$fuera\sub" "$t\sub"; Avisos
  & $op mira "$t\sub"; & $op mira "$t\sub\dentro.txt"
}
& $op borra "$t\solo-nube.txt"; Avisos
& $op borra "$t\otro.txt"; Avisos

"`n=== 2. Raíz"
[Nube]::PonCarpeta("B4BFCC3A-DB2C-424C-B029-7FE99A87C641", $desk)
[Nube]::PonCarpeta("FDD39AD0-238F-46AF-ADB4-6C85480369C7", $docs)
"Escritorio: $([Environment]::GetFolderPath('Desktop'))  Documentos: $([Environment]::GetFolderPath('MyDocuments'))"
$app = "$env:ProgramFiles\Nubarron"
New-Item -ItemType Directory -Force $app, "$docs\My Games\Nubarron", "$docs\Nubarron" | Out-Null
Copy-Item $op "$app\nubarron.exe"
[IO.File]::WriteAllText("$docs\My Games\Nubarron\partida.sav", "nivel 12")
[IO.File]::WriteAllText("$docs\Nubarron\notas.txt", "mis notas")
$s = (New-Object -ComObject WScript.Shell).CreateShortcut("$desk\Nubarron.lnk"); $s.TargetPath = "$app\nubarron.exe"; $s.Save()
$s = (New-Object -ComObject WScript.Shell).CreateShortcut("$desk\Muerto.lnk"); $s.TargetPath = "$env:ProgramFiles\Programa que no esta\nada.exe"; $s.Save()
$k = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Nubarron"; New-Item -Force $k | Out-Null
foreach ($v in @{ DisplayName = "Nubarron"; Publisher = "Casa Prueba"; DisplayVersion = "1.0"; InstallLocation = $app }.GetEnumerator()) { New-ItemProperty -Force $k -Name $v.Key -Value $v.Value | Out-Null }
[Nube]::SubeTodo($desk); [Nube]::SubeTodo($docs)
& $op mira "$desk\Nubarron.lnk"
"--- scan"
& $Cli --lang es scan Nubarron
"--- orphans"
& $Cli --lang es orphans
"--- uninstall"
& $Cli --lang es uninstall Nubarron --force --yes
"código $LASTEXITCODE"; Avisos
"queda el acceso directo: $(Test-Path "$desk\Nubarron.lnk"); las partidas: $(Test-Path "$docs\My Games\Nubarron\partida.sav")"
$q = & $Cli --lang es quarantine list --json | ConvertFrom-Json
foreach ($x in @($q)) { "--- restore $($x.id)"; & $Cli --lang es quarantine restore $x.id; "código $LASTEXITCODE"; Avisos }
"vuelve el acceso directo: $(Test-Path "$desk\Nubarron.lnk")"
& $op mira "$desk\Nubarron.lnk"
"--- orphans --remove"
& $Cli --lang es orphans --remove --yes
"código $LASTEXITCODE"; Avisos
"queda el muerto: $(Test-Path "$desk\Muerto.lnk")"
exit 0
