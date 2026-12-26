# Qué contesta Windows al pedirle un punto de restauración: apagado, encendido, y por los dos caminos que usa Raíz.
$ErrorActionPreference = "Continue"
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Sr {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode, Pack = 1)]
  public struct Info { public uint Event; public uint Type; public long Seq; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Desc; }
  [StructLayout(LayoutKind.Sequential, Pack = 1)]
  public struct Status { public uint Code; public long Seq; }
  [DllImport("srclient.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  [return: MarshalAs(UnmanagedType.Bool)]
  public static extern bool SRSetRestorePointW(ref Info i, out Status s);
  public static string Go(string d) {
    var i = new Info { Event = 100, Type = 1, Seq = 0, Desc = d }; Status s; var t = System.Diagnostics.Stopwatch.StartNew();
    try {
      bool ok = SRSetRestorePointW(ref i, out s); int e = Marshal.GetLastWin32Error();
      string r = "ok=" + ok + " estado=" + s.Code + " último=" + e + " número=" + s.Seq + " en " + t.ElapsedMilliseconds + " ms";
      if (ok) { i = new Info { Event = 101, Type = 1, Seq = s.Seq, Desc = "" }; SRSetRestorePointW(ref i, out s); r += " | fin: " + s.Code; }
      return r;
    } catch (Exception x) { return x.GetType().Name + ": " + x.Message; }
  }
}
"@
function Mira($t) {
  "--- $t"
  $k = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore"
  Get-ItemProperty $k -ErrorAction SilentlyContinue | Select-Object * -ExcludeProperty PS* | Format-List | Out-String | ForEach-Object Trim
  "SPP\Clients: " + ((Get-Item "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients" -ErrorAction SilentlyContinue).Property -join ", ")
}
function PorPowerShell($t) {
  $w = [Diagnostics.Stopwatch]::StartNew()
  $env:RAIZ_ARG = $t
  $r = powershell.exe -NoProfile -NonInteractive -Command "[Console]::OutputEncoding=[Text.Encoding]::UTF8; `$ErrorActionPreference='Stop'; try { Checkpoint-Computer -Description `$env:RAIZ_ARG -RestorePointType APPLICATION_UNINSTALL } catch { [Console]::Error.WriteLine(`$_.Exception.Message); exit 1 }" 2>&1 | Out-String
  "PowerShell: código $LASTEXITCODE en $($w.ElapsedMilliseconds) ms: $($r.Trim())"
}
(Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, OSArchitecture | Format-List | Out-String).Trim()
"srclient.dll: " + (Test-Path "$env:SystemRoot\System32\srclient.dll")
Mira "tal como viene"
"directo: " + [Sr]::Go("Raíz: prueba 1")
PorPowerShell "Raíz: prueba 2"
"--- encenderlo"
powershell.exe -NoProfile -Command "Enable-ComputerRestore -Drive 'C:\'; Get-ComputerRestorePoint | Format-Table -AutoSize | Out-String" 2>&1 | Out-String
Mira "encendido"
"directo: " + [Sr]::Go("Raíz: prueba 3")
PorPowerShell "Raíz: prueba 4"
New-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore" SystemRestorePointCreationFrequency -Value 0 -PropertyType DWord -Force | Out-Null
"sin el límite de uno al día:"
"directo: " + [Sr]::Go("Raíz: prueba 5")
PorPowerShell "Raíz: prueba 6"
powershell.exe -NoProfile -Command "Get-ComputerRestorePoint | Format-Table -AutoSize | Out-String" 2>&1 | Out-String
"--- apagarlo otra vez"
powershell.exe -NoProfile -Command "Disable-ComputerRestore -Drive 'C:\'" 2>&1 | Out-String
Mira "apagado a mano"
"directo: " + [Sr]::Go("Raíz: prueba 7")
PorPowerShell "Raíz: prueba 8"
exit 0
