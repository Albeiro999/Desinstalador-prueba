# Qué dice la lista de puntos de restauración, segundo a segundo, justo después de crear uno.
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class SR {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode, Pack = 1)]
  public struct Info { public uint Evento, Tipo; public long Numero; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Nombre; }
  [StructLayout(LayoutKind.Sequential, Pack = 1)]
  public struct Estado { public uint Codigo; public long Numero; }
  [DllImport("srclient.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool SRSetRestorePointW(ref Info i, out Estado e);
  public static string Pide(uint evento, long numero, string nombre, out long salida) {
    var i = new Info { Evento = evento, Tipo = 1, Numero = numero, Nombre = nombre }; Estado e;
    var t = System.Diagnostics.Stopwatch.StartNew(); bool ok = SRSetRestorePointW(ref i, out e); salida = e.Numero;
    return "ok=" + ok + " estado=" + e.Codigo + " numero=" + e.Numero + " en " + t.ElapsedMilliseconds + " ms";
  }
}
'@
$sr = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore"
Enable-ComputerRestore -Drive "C:\" -ErrorAction Continue
Set-ItemProperty $sr -Name SystemRestorePointCreationFrequency -Value 0 -Type DWord
function Lista { (Get-ComputerRestorePoint -ErrorAction SilentlyContinue | ForEach-Object { "$($_.SequenceNumber):[$($_.Description)] tipo=$($_.RestorePointType) evento=$($_.EventType) $([int]((Get-Date) - $_.ConvertToDateTime($_.CreationTime)).TotalSeconds)s" }) -join " | " }
"antes: $(Lista)"
foreach ($fin in "", "igual", "saltado", "saltado otra vez") {
  # Como lo tiene todo el mundo: uno al día.
  if ($fin -eq "saltado") { Remove-ItemProperty $sr -Name SystemRestorePointCreationFrequency }
  $nombre = "Raíz: prueba con el final '$fin' (64-bit x64)"
  "=== $nombre"
  $n = 0L; $m = 0L
  "principio: $([SR]::Pide(100, 0, $nombre, [ref]$n))"
  "  lista: $(Lista)"
  "final: $([SR]::Pide(101, $n, $(if ($fin) { $nombre } else { '' }), [ref]$m))"
  $t = [Diagnostics.Stopwatch]::StartNew(); $antes = ""
  while ($t.Elapsed.TotalSeconds -lt $(if ($fin -like "salt*") { 15 } else { 8 })) {
    $l = Lista; $c = $l -replace '-?\d+s', ''
    if ($c -ne $antes) { "  a los $([int]$t.Elapsed.TotalSeconds) s: $l"; $antes = $c }
    Start-Sleep -Milliseconds 400
  }
}
exit 0
