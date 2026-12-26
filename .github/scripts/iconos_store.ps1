# Temporal: cómo guarda Windows el acceso directo de una app de la Store.
$ErrorActionPreference = "Continue"
$sale = New-Item -ItemType Directory -Force iconos
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
[ComImport, Guid("00021401-0000-0000-C000-000000000046")] class Enlace { }
[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
interface IShellLinkW {
  void GetPath(IntPtr a, int b, IntPtr c, uint d);
  void GetIDList(out IntPtr p);
  void SetIDList(IntPtr p);
}
public static class Iconos {
  [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
  static extern void SHParseDisplayName(string name, IntPtr bind, out IntPtr pidl, uint sfgao, out uint o);
  public static void Hacer(string cual, string donde) {
    IntPtr p; uint o;
    SHParseDisplayName(cual, IntPtr.Zero, out p, 0, out o);
    object l = new Enlace();
    ((IShellLinkW)l).SetIDList(p);
    ((IPersistFile)l).Save(donde, true);
    Marshal.FreeCoTaskMem(p);
  }
}
'@
$apps = (New-Object -ComObject Shell.Application).Namespace('shell:AppsFolder').Items() | Where-Object { $_.Path -match '_[a-z0-9]{13}!' }
"Apps de la Store en el menú Inicio: $(@($apps).Count)"
$cuales = @('windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel') + @($apps | Where-Object { $_.Path -match 'Calculator|Clipchamp|Solitaire|Photos' } | ForEach-Object Path)
$n = 0
foreach ($c in $cuales) {
  $n++
  foreach ($como in 'wscript', 'explorador') {
    $f = Join-Path $sale "$n-$como.lnk"
    try {
      if ($como -eq 'wscript') { $s = (New-Object -ComObject WScript.Shell).CreateShortcut($f); $s.TargetPath = "shell:AppsFolder\$c"; $s.Save() }
      else { [Iconos]::Hacer("shell:AppsFolder\$c", $f) }
      $b = [IO.File]::ReadAllBytes($f)
      $marcas = [BitConverter]::ToUInt32($b, 20)
      $lista = if ($marcas -band 1) { [BitConverter]::ToUInt16($b, 76) } else { 0 }
      $id = $b[78..(77 + $lista)]
      $aqui = foreach ($i in 0..($id.Count - 2)) { if ($id[$i] -eq 0x21 -and $id[$i + 1] -eq 0) { $i } }
      $destino = (New-Object -ComObject WScript.Shell).CreateShortcut($f).TargetPath
      "{0} | {1} | {2} bytes, marcas {3:x}, lista {4}, «!» en {5}, destino «{6}»" -f $c, $como, $b.Count, $marcas, $lista, ($aqui -join ','), $destino
    } catch { "$c | $como | $($_.Exception.Message)" }
  }
}
# Lo que ofrece el botón derecho en un acceso directo así, y qué ruta da.
$it = (New-Object -ComObject Shell.Application).Namespace($sale.FullName).ParseName('1-explorador.lnk')
"Botón derecho: " + (($it.Verbs() | ForEach-Object Name) -join ' | ')
