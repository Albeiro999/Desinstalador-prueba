// Lo que ve y puede hacer un programa cualquiera con un archivo de la nube.
using System; using System.ComponentModel; using System.IO; using System.Runtime.InteropServices;
class Op {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct Find { public uint attrs; public long c, a, w; public uint sh, sl, tag, r1; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string name; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 14)] public string alt; }
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr FindFirstFileW(string p, out Find f);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool MoveFileExW(string a, string b, uint f);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateHardLinkW(string a, string b, IntPtr s);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CopyFileW(string a, string b, bool f);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool DeleteFileW(string a);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool RemoveDirectoryW(string a);
  [DllImport("ntdll.dll")] static extern sbyte RtlQueryProcessPlaceholderCompatibilityMode();
  static string R(bool ok) { int e = Marshal.GetLastWin32Error(); return ok ? "bien" : "error " + e + ": " + new Win32Exception(e).Message; }
  static int Main(string[] a) {
    Console.OutputEncoding = System.Text.Encoding.UTF8;
    if (a[0] == "modo") { Console.WriteLine("modo " + RtlQueryProcessPlaceholderCompatibilityMode()); return 0; }
    var t = System.Diagnostics.Stopwatch.StartNew(); string r = "";
    if (a[0] == "mira") { Find f; r = FindFirstFileW(a[1], out f) == new IntPtr(-1) ? R(false) : string.Format("atributos {0:X8} etiqueta {1:X8} tamaño {2}", f.attrs, (f.attrs & 0x400) != 0 ? f.tag : 0, f.sl); }
    if (a[0] == "mueve") r = R(MoveFileExW(a[1], a[2], 0));
    if (a[0] == "enlaza") r = R(CreateHardLinkW(a[2], a[1], IntPtr.Zero));
    if (a[0] == "copia") r = R(CopyFileW(a[1], a[2], true));
    if (a[0] == "borra") r = R(Directory.Exists(a[1]) ? RemoveDirectoryW(a[1]) : DeleteFileW(a[1]));
    if (a[0] == "lee") try { var b = File.ReadAllBytes(a[1]); r = b.Length + " bytes: " + System.Text.Encoding.UTF8.GetString(b, 0, Math.Min(b.Length, 20)); } catch (Exception e) { r = e.Message; }
    Console.WriteLine("{0} {1} -> {2} ({3} ms)", a[0], string.Join(" => ", a, 1, a.Length - 1), r, t.ElapsedMilliseconds);
    return 0;
  }
}
