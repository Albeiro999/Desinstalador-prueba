# Qué contesta Windows al pedirle un punto de restauración con la protección encendida y apagada. Solo para probar.
$ErrorActionPreference = 'Continue'
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class SR {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode, Pack = 1)] public struct INFO { public int ev; public int tipo; public long num; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string desc; }
  [StructLayout(LayoutKind.Sequential, Pack = 1)] public struct EST { public int estado; public long num; }
  [DllImport("srclient.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool SRSetRestorePointW(ref INFO i, out EST s);
  public static string Pide(string d) {
    var i = new INFO { ev = 100, tipo = 1, num = 0, desc = d }; EST s;
    bool ok = SRSetRestorePointW(ref i, out s); int e = Marshal.GetLastWin32Error();
    string r = "ok=" + ok + " estado=" + s.estado + " num=" + s.num + " LastError=" + e;
    if (ok) { var f = new INFO { ev = 101, tipo = 1, num = s.num, desc = "" }; EST t; bool k = SRSetRestorePointW(ref f, out t); r += " | cierre ok=" + k + " estado=" + t.estado; }
    return r;
  }
}
'@
$k = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore'
function Mira($que) {
  "--- $que"
  $p = Get-ItemProperty $k
  "   RPSessionInterval=$($p.RPSessionInterval) DisableSR=$($p.DisableSR) FirstRun=$($p.FirstRun) Freq=$($p.SystemRestorePointCreationFrequency)"
  "   puntos: $((Get-ComputerRestorePoint -ErrorAction SilentlyContinue | ForEach-Object { "$($_.SequenceNumber):$($_.Description)" }) -join ' | ')"
  "   sombras: $(@(Get-CimInstance Win32_ShadowCopy -ErrorAction SilentlyContinue).Count), sitio: $((Get-CimInstance Win32_ShadowStorage -ErrorAction SilentlyContinue | ForEach-Object { "$($_.UsedSpace)/$($_.MaxSpace)" }) -join ' ')"
  "   SPP: $((Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients' -ErrorAction SilentlyContinue).'{09F7EDC5-294E-4180-AF6A-FB0E6A0E9513}' -join ' ; ')"
}
New-ItemProperty $k -Name SystemRestorePointCreationFrequency -Value 0 -PropertyType DWord -Force | Out-Null
Mira 'como viene'
"   pido: $([SR]::Pide('Raíz: como viene'))"; Start-Sleep 2
Mira 'después'
try { Disable-ComputerRestore -Drive 'C:\' -ErrorAction Stop; '   apagada' } catch { "   no se deja apagar: $($_.Exception.Message)" }
Mira 'apagada'
"   pido: $([SR]::Pide('Raíz: apagada'))"; Start-Sleep 2
Mira 'después'
try { Enable-ComputerRestore -Drive 'C:\' -ErrorAction Stop; '   encendida' } catch { "   no se deja encender: $($_.Exception.Message)" }
Mira 'encendida'
"   pido: $([SR]::Pide('Raíz: encendida'))"; Start-Sleep 2
Mira 'después'
Disable-ComputerRestore -Drive 'C:\'
Mira 'apagada otra vez'
"   pido: $([SR]::Pide('Raíz: apagada otra vez'))"; Start-Sleep 2
Mira 'después'
try { Checkpoint-Computer -Description 'Con PowerShell' -RestorePointType APPLICATION_UNINSTALL -ErrorAction Stop; '   Checkpoint-Computer dice que sí' } catch { "   Checkpoint-Computer: $($_.Exception.Message)" }
Mira 'al final'
