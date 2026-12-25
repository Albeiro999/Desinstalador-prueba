# E: «Raiz Prueba Uno» deja casi todo al desinstalarse; «Raiz Prueba Dos», del mismo fabricante,
# no puede perder nada, ni lo común, ni los documentos a los que apuntan las uniones de Uno.
Write-Host "`n=================== Raiz Prueba Uno y Dos"
$build = Join-Path $env:RUNNER_TEMP "rp"; New-Item -ItemType Directory -Force $build | Out-Null
$csc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
@'
using System; using System.IO; using System.Threading;
class App { static int Main(string[] a) {
  if (a.Length > 0 && a[0] == "--check")
    return File.Exists(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonProgramFiles), @"Raiz Prueba\comun.dat")) ? 0 : 1;
  Thread.Sleep(1000); return 0; } }
'@ | Set-Content "$build\app.cs"
@'
using System.ServiceProcess;
class S : ServiceBase { static void Main() { ServiceBase.Run(new S()); } }
'@ | Set-Content "$build\svc.cs"
# Como los de verdad: se copia a Temp para poder borrarse, y no toca lo que no instaló.
@'
using System; using System.Diagnostics; using System.IO; using System.Reflection; using System.Threading; using Microsoft.Win32;
class U { static void Main(string[] a) {
  string me = Assembly.GetExecutingAssembly().Location;
  if (a.Length == 0) {
    string tmp = Path.Combine(Path.GetTempPath(), "rp-uninstall.exe");
    File.Copy(me, tmp, true);
    Process.Start(new ProcessStartInfo(tmp, "\"" + Path.GetDirectoryName(me) + "\"") { UseShellExecute = false });
    return;
  }
  Thread.Sleep(1500);
  Delete(a[0]);
  using (var k = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64).OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", true))
    foreach (var n in k.GetSubKeyNames()) {
      bool mine;
      using (var s = k.OpenSubKey(n)) mine = (s.GetValue("InstallLocation") as string) == a[0];
      if (mine) k.DeleteSubKeyTree(n);
    }
}
static void Delete(string d) {
  foreach (var f in Directory.GetFiles(d)) try { File.Delete(f); } catch {}
  foreach (var s in Directory.GetDirectories(d))
    if ((File.GetAttributes(s) & FileAttributes.ReparsePoint) == 0) Delete(s);
  try { Directory.Delete(d); } catch {}
} }
'@ | Set-Content "$build\un.cs"
& $csc /nologo /out:"$build\app.exe" "$build\app.cs"
& $csc /nologo /out:"$build\svc.exe" /r:System.ServiceProcess.dll "$build\svc.cs"
& $csc /nologo /out:"$build\uninstall.exe" "$build\un.cs"
if (-not (Test-Path "$build\uninstall.exe")) { throw "csc no compiló" }

$vendor = "$env:ProgramFiles\Raiz Prueba"; $uno = "$vendor\Uno"; $dos = "$vendor\Dos"; $comun = "$env:CommonProgramFiles\Raiz Prueba"
$docs1 = "$Docs\RaizDocs"; $docs2 = "$Docs\RaizDocs2"
$pdUno = "$env:ProgramData\Raiz Prueba\Uno"; $adUno = "$env:APPDATA\Raiz Prueba\Uno"; $ldUno = "$env:LOCALAPPDATA\Raiz Prueba\Uno"
$menu = "$StartCommon\Raiz Prueba"
$un = "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
$appPath = "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\uno.exe"
$envKey = "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"
$pathOrig = [string](Get-Item "HKLM:\$envKey").GetValue("Path", "", "DoNotExpandEnvironmentNames")

function Entry($name, $dir) {
  $k = "HKLM:\$un\$name"; New-Item -Force $k | Out-Null
  foreach ($v in @{ DisplayName = $name; Publisher = "Raiz Prueba"; DisplayVersion = "1.0"; InstallLocation = $dir; UninstallString = "`"$dir\uninstall.exe`"" }.GetEnumerator()) {
    New-ItemProperty $k -Name $v.Key -Value $v.Value -Force | Out-Null
  }
}
function InstalaUno {
  New-Item -ItemType Directory -Force "$uno\bin", $docs1, $docs2, $menu | Out-Null
  Copy-Item "$build\app.exe" "$uno\uno.exe" -Force; Copy-Item "$build\svc.exe", "$build\uninstall.exe" $uno -Force
  Archivo "$uno\bin\ayuda.txt" "uno"
  Archivo "$docs1\carta.docx" "mi carta"; Archivo "$docs2\cuentas.xlsx" "mis cuentas"
  New-Item -ItemType Junction -Path "$uno\Mis documentos" -Target $docs1 -Force | Out-Null
  Entry "Raiz Prueba Uno" $uno
  Archivo "$pdUno\datos.dat" "programdata"; Archivo "$adUno\ajustes.ini" "appdata"; Archivo "$ldUno\cache.bin" "local"
  New-Item -ItemType Junction -Path "$pdUno\documentos" -Target $docs2 -Force | Out-Null
  # Algo tuyo entre sus cosas: una partida guardada.
  Archivo "$ldUno\Saves\partida1.sav" "doscientas horas"
  foreach ($h in "HKLM", "HKCU") {
    New-Item -Force "${h}:\SOFTWARE\Raiz Prueba\Uno\Opciones" | Out-Null
    New-ItemProperty "${h}:\SOFTWARE\Raiz Prueba\Uno" -Name Ruta -Value $uno -Force | Out-Null
    New-ItemProperty "${h}:\SOFTWARE\Raiz Prueba\Uno\Opciones" -Name N -Value 7 -PropertyType DWord -Force | Out-Null
  }
  New-Item -Force "HKLM:\$appPath" | Out-Null; Set-Item "HKLM:\$appPath" -Value "$uno\uno.exe"
  New-Item -Force "HKLM:\SOFTWARE\Classes\.rpuno" | Out-Null; Set-Item "HKLM:\SOFTWARE\Classes\.rpuno" -Value "RaizPruebaUno.Doc"
  New-Item -Force "HKLM:\SOFTWARE\Classes\RaizPruebaUno.Doc\shell\open\command" | Out-Null
  Set-Item "HKLM:\SOFTWARE\Classes\RaizPruebaUno.Doc\shell\open\command" -Value "`"$uno\uno.exe`" `"%1`""
  # Con «;» al final, como queda el PATH de muchos equipos.
  Set-ItemProperty "HKLM:\$envKey" -Name Path -Value "$pathOrig;$uno\bin;" -Type ExpandString
  netsh advfirewall firewall add rule name="Raiz Prueba Uno" dir=in action=allow program="$uno\uno.exe" | Out-Null
  Acceso "$menu\Raiz Prueba Uno.lnk" "$uno\uno.exe"; Acceso "$PublicDesktop\Raiz Prueba Uno.lnk" "$uno\uno.exe"
  New-ItemProperty $RunCU -Name "Raiz Prueba Uno" -Value "`"$uno\uno.exe`" /bandeja" -Force | Out-Null
  sc.exe create RaizPruebaUnoSvc binPath= "`"$uno\svc.exe`"" start= auto DisplayName= "Raiz Prueba Uno" | Out-Null
  Start-Service RaizPruebaUnoSvc
  Tarea "Raiz Prueba Uno" "$uno\uno.exe" -AlEntrar
}
# Dos y lo común.
New-Item -ItemType Directory -Force $dos, $comun, $menu | Out-Null
Copy-Item "$build\app.exe" "$dos\dos.exe" -Force; Copy-Item "$build\uninstall.exe" $dos -Force
Archivo "$comun\comun.dat" "lo usan los dos"
Archivo "$env:ProgramData\Raiz Prueba\Dos\datos.dat" "dos"; Archivo "$env:APPDATA\Raiz Prueba\Dos\ajustes.ini" "dos"; Archivo "$env:LOCALAPPDATA\Raiz Prueba\Dos\cache.bin" "dos"
foreach ($h in "HKLM", "HKCU") { New-Item -Force "${h}:\SOFTWARE\Raiz Prueba\Dos" | Out-Null; New-ItemProperty "${h}:\SOFTWARE\Raiz Prueba\Dos" -Name Ruta -Value $dos -Force | Out-Null }
Acceso "$menu\Raiz Prueba Dos.lnk" "$dos\dos.exe"
Entry "Raiz Prueba Dos" $dos

function HuellaAjeno {
  [ordered]@{
    dos = Huella $dos; comun = Huella $comun; docs1 = Huella $docs1; docs2 = Huella $docs2
    pd = Huella "$env:ProgramData\Raiz Prueba\Dos"; ad = Huella "$env:APPDATA\Raiz Prueba\Dos"; ld = Huella "$env:LOCALAPPDATA\Raiz Prueba\Dos"
    menu = Huella "$menu\Raiz Prueba Dos.lnk"
    hklm = HuellaClave LocalMachine "SOFTWARE\Raiz Prueba\Dos"; hkcu = HuellaClave CurrentUser "Software\Raiz Prueba\Dos"
    entrada = HuellaClave LocalMachine "$un\Raiz Prueba Dos"
  }
}
function CompruebaAjeno($ref, $cuando) {
  $now = HuellaAjeno
  $mal = @($ref.Keys | Where-Object { $now[$_] -cne $ref[$_] })
  foreach ($k in $mal) { Fallo "${cuando}: cambió algo de Dos o de tus documentos ($k): $($ref[$k]) -> $($now[$k])" }
  if (-not $mal) { Bien "${cuando}: Dos, lo común y los documentos siguen igual" }
  & "$dos\dos.exe" --check
  Comprueba ($LASTEXITCODE -eq 0) "${cuando}: Dos sigue funcionando"
}
function HuellaUno {
  [ordered]@{
    dir = Huella $uno; pd = Huella $pdUno; ad = Huella $adUno; ld = Huella $ldUno
    menu = Huella "$menu\Raiz Prueba Uno.lnk"; escritorio = Huella "$PublicDesktop\Raiz Prueba Uno.lnk"
    hklm = HuellaClave LocalMachine "SOFTWARE\Raiz Prueba\Uno"; hkcu = HuellaClave CurrentUser "Software\Raiz Prueba\Uno"
    appPaths = HuellaClave LocalMachine $appPath; progid = HuellaClave LocalMachine "SOFTWARE\Classes\RaizPruebaUno.Doc"
    path = HuellaValor LocalMachine $envKey "Path"
    run = HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "Raiz Prueba Uno"
    tarea = HuellaTarea "Raiz Prueba Uno"
    regla = Regla "Raiz Prueba Uno"
    servicio = HuellaClave LocalMachine "SYSTEM\CurrentControlSet\Services\RaizPruebaUnoSvc"
  }
}
function QuitaUno($vuelta) {
  $reglas = FotoReglas
  $suyas = NombresRegla "Raiz Prueba Uno"
  $u = RaizJson @("uninstall", "Raiz Prueba Uno", "--yes", "--silent") "Uno ($vuelta) uninstall"
  if (-not $u) { return }
  CompruebaRegistro $u.record "Uno ($vuelta)"
  foreach ($d in $uno, $pdUno, $adUno, "$menu\Raiz Prueba Uno.lnk", "$PublicDesktop\Raiz Prueba Uno.lnk", "HKLM:\$un\Raiz Prueba Uno",
      "HKLM:\SOFTWARE\Raiz Prueba\Uno", "HKCU:\SOFTWARE\Raiz Prueba\Uno", "HKLM:\$appPath", "HKLM:\SOFTWARE\Classes\RaizPruebaUno.Doc") {
    Comprueba (-not (Test-Path -LiteralPath $d)) "Uno ($vuelta) sin $d"
  }
  Comprueba (-not (Get-Service RaizPruebaUnoSvc -ErrorAction SilentlyContinue)) "Uno ($vuelta) sin el servicio"
  Comprueba ((HuellaTarea "Raiz Prueba Uno") -eq "(no está)") "Uno ($vuelta) sin la tarea"
  Comprueba ((HuellaValor CurrentUser "Software\Microsoft\Windows\CurrentVersion\Run" "Raiz Prueba Uno") -eq "(no está)") "Uno ($vuelta) sin Run"
  $path = (HuellaValor LocalMachine $envKey "Path")
  Comprueba ($path -ceq "ExpandString=$pathOrig;") "Uno ($vuelta) quita solo su entrada del PATH"
  if ($path -cne "ExpandString=$pathOrig;") { Write-Host "   esperado: ExpandString=$pathOrig;`n   hay: $path" }
  $porDefecto = (Get-Item "HKLM:\SOFTWARE\Classes\.rpuno" -ErrorAction SilentlyContinue).GetValue("")
  Comprueba (-not $porDefecto) "Uno ($vuelta) .rpuno ya no apunta a su tipo ($porDefecto)"
  Comprueba ((Regla "Raiz Prueba Uno") -eq "(no está)") "Uno ($vuelta) sin la regla del cortafuegos en el registro"
  Comprueba (-not (VeRegla "Raiz Prueba Uno")) "Uno ($vuelta) Get-NetFirewallRule ya no ve su regla"
  DiceReglaEnMarcha "Raiz Prueba Uno" "Uno ($vuelta) quitado"
  CompruebaOtrasReglas $reglas $suyas "Uno ($vuelta)"
  Comprueba ($u.left_untouched -contains $ldUno) "Uno ($vuelta) dice que deja tu partida: $($u.left_untouched -join ', ')"
  Comprueba ((Huella $ldUno) -ceq $antesUno.ld) "Uno ($vuelta) no toca la carpeta con tu partida"
  return $u
}
# Sin esto, «ya no está» podría ser que nunca se creó.
function CompruebaPuesto($que) {
  $now = HuellaUno
  $mal = @($now.Keys | Where-Object { $now[$_] -eq "(no está)" })
  Comprueba (-not $mal -and (VeRegla "Raiz Prueba Uno") -and (Get-Service RaizPruebaUnoSvc -ErrorAction SilentlyContinue)) "Uno ($que) queda instalado entero $($mal -join ', ')"
}

InstalaUno
Start-Sleep 2
$ajeno = HuellaAjeno
$antesUno = HuellaUno
CompruebaPuesto "1"
$foto = Foto
$ensayo = RaizJson @("uninstall", "Raiz Prueba Uno", "--dry-run") "Uno ensayo"
if ($ensayo) { Muestra $ensayo.report }

$u = QuitaUno "1"
CompruebaAjeno $ajeno "tras quitar Uno"
CompruebaResto $foto (Foto) 'Raiz ?Prueba ?Uno|RaizPruebaUno|\\Uno(\\|$)|App Paths\\uno\.exe' "Uno"

if ($u) {
  $d = Raiz @("quarantine", "restore", $u.record.id)
  Write-Host $d.out
  Comprueba ($d.code -eq 0) "Uno quarantine restore -> código $($d.code) $($d.err)"
  CompruebaDevuelto $u.record "Uno" $uno
  CompruebaVeRegla "Raiz Prueba Uno" "Uno devuelto"
  $despues = HuellaUno
  foreach ($k in $antesUno.Keys) {
    # El desinstalador propio ya borró sus archivos: de la carpeta solo vuelve lo que quedaba.
    if ($k -eq "dir") { continue }
    Comprueba ($despues[$k] -ceq $antesUno[$k]) "Uno devuelto igual: $k"
    if ($despues[$k] -cne $antesUno[$k]) { Write-Host "   antes: $($antesUno[$k])`n   ahora: $($despues[$k])" }
  }
  $j = Get-Item "$uno\Mis documentos" -Force -ErrorAction SilentlyContinue
  Comprueba ($j.LinkType -eq "Junction") "Uno devuelve la unión como unión"
  CompruebaAjeno $ajeno "tras devolver Uno"
  $del = Raiz @("quarantine", "delete", $u.record.id)
  Comprueba ($del.code -eq 0) "Uno quarantine delete $($del.err)"
}

# Otra vez, para vaciar lo guardado con las uniones dentro.
sc.exe delete RaizPruebaUnoSvc | Out-Null
InstalaUno
Start-Sleep 2
CompruebaPuesto "2"
$antesUno = HuellaUno
$u = QuitaUno "2"
if ($u) {
  $del = Raiz @("quarantine", "delete", $u.record.id)
  Comprueba ($del.code -eq 0 -and -not (Test-Path "$Quarantine\$($u.record.id)")) "Uno quarantine delete con uniones dentro $($del.err)"
  CompruebaAjeno $ajeno "tras vaciar lo guardado de Uno"
}
