// Una carpeta «en la nube» como la de OneDrive, con la misma pieza de Windows (Cloud Files).
using System;
using System.Collections.Concurrent;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;

public static class Nube {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct Registro {
    public uint StructSize;
    [MarshalAs(UnmanagedType.LPWStr)] public string ProviderName;
    [MarshalAs(UnmanagedType.LPWStr)] public string ProviderVersion;
    public IntPtr SyncRootIdentity; public uint SyncRootIdentityLength;
    public IntPtr FileIdentity; public uint FileIdentityLength;
    public Guid ProviderId;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct Normas {
    public uint StructSize;
    public ushort Hydration, HydrationModifier, Population, PopulationModifier;
    public uint InSync, HardLink, PlaceholderManagement;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct Info {
    public uint StructSize; public long ConnectionKey; public IntPtr CallbackContext, VolumeGuidName, VolumeDosName;
    public uint VolumeSerialNumber; public long SyncRootFileId; public IntPtr SyncRootIdentity; public uint SyncRootIdentityLength;
    public long FileId, FileSize; public IntPtr FileIdentity; public uint FileIdentityLength; public IntPtr NormalizedPath;
    public long TransferKey; public byte PriorityHint; public IntPtr CorrelationVector, ProcessInfo; public long RequestKey;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct Orden {
    public uint StructSize, Type; public long ConnectionKey, TransferKey; public IntPtr CorrelationVector, SyncStatus; public long RequestKey;
  }
  delegate void Aviso(IntPtr info, IntPtr datos);

  [DllImport("cldapi.dll", CharSet = CharSet.Unicode)] static extern int CfRegisterSyncRoot(string path, ref Registro r, ref Normas n, uint flags);
  [DllImport("cldapi.dll", CharSet = CharSet.Unicode)] static extern int CfUnregisterSyncRoot(string path);
  [DllImport("cldapi.dll", CharSet = CharSet.Unicode)] static extern int CfConnectSyncRoot(string path, IntPtr table, IntPtr ctx, uint flags, out long key);
  [DllImport("cldapi.dll")] static extern int CfDisconnectSyncRoot(long key);
  [DllImport("cldapi.dll")] static extern int CfConvertToPlaceholder(IntPtr h, byte[] id, uint len, uint flags, IntPtr usn, IntPtr overlapped);
  [DllImport("cldapi.dll")] static extern int CfExecute(ref Orden o, IntPtr datos);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateFileW(string p, uint access, uint share, IntPtr sa, uint disp, uint flags, IntPtr t);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern int SHSetKnownFolderPath(ref Guid id, uint flags, IntPtr token, string path);

  static long llave;
  static readonly Aviso aviso_datos = Datos, aviso_borrar = Borrar, aviso_mover = Mover;
  public static readonly ConcurrentQueue<string> Visto = new ConcurrentQueue<string>();

  static void Ve(int hr, string que) { if (hr < 0) throw new Exception(que + ": 0x" + hr.ToString("X8") + " " + (new Win32Exception(hr)).Message); }

  public static void Registra(string raiz) {
    var r = new Registro { ProviderName = "Nube de prueba", ProviderVersion = "1.0", ProviderId = new Guid("5e1f4c1a-7a55-4a55-9a55-5a55c0debabe") };
    r.StructSize = (uint)Marshal.SizeOf(r);
    // Archivos que se bajan enteros al abrirlos; las carpetas ya están completas.
    var n = new Normas { Hydration = 2, Population = 3 };
    n.StructSize = (uint)Marshal.SizeOf(n);
    Ve(CfRegisterSyncRoot(raiz, ref r, ref n, 0), "CfRegisterSyncRoot");
  }
  public static void Quita(string raiz) { Ve(CfUnregisterSyncRoot(raiz), "CfUnregisterSyncRoot"); }

  /// Como si OneDrive estuviera en marcha.
  public static void Conecta(string raiz) {
    var filas = new[] { Tuple.Create(0u, aviso_datos), Tuple.Create(9u, aviso_borrar), Tuple.Create(11u, aviso_mover) };
    IntPtr t = Marshal.AllocHGlobal(16 * (filas.Length + 1));
    for (int i = 0; i < filas.Length; i++) {
      Marshal.WriteInt64(t, 16 * i, filas[i].Item1);
      Marshal.WriteIntPtr(t, 16 * i + 8, Marshal.GetFunctionPointerForDelegate(filas[i].Item2));
    }
    Marshal.WriteInt64(t, 16 * filas.Length, 0xFFFFFFFFL);
    Marshal.WriteIntPtr(t, 16 * filas.Length + 8, IntPtr.Zero);
    Ve(CfConnectSyncRoot(raiz, t, IntPtr.Zero, 0, out llave), "CfConnectSyncRoot");
  }
  public static void Desconecta() { Ve(CfDisconnectSyncRoot(llave), "CfDisconnectSyncRoot"); }

  /// Lo sube a la nube. `vacio`: aquí se queda solo el nombre.
  public static void Sube(string path, bool vacio) {
    bool dir = Directory.Exists(path);
    // Leer sus atributos, escribir en él y cambiar sus permisos.
    IntPtr h = CreateFileW(path, 0x80 | 0x40000 | (dir ? 0x1u : 0x3u), vacio ? 0u : 7u, IntPtr.Zero, 3, 0x02000000 | 0x00200000, IntPtr.Zero);
    if (h == new IntPtr(-1)) throw new Win32Exception(Marshal.GetLastWin32Error(), path);
    try {
      var id = System.Text.Encoding.UTF8.GetBytes("id de prueba");
      Ve(CfConvertToPlaceholder(h, id, (uint)id.Length, 1u | (vacio ? 2u : 0u), IntPtr.Zero, IntPtr.Zero), "CfConvertToPlaceholder " + path);
    } finally { CloseHandle(h); }
  }
  public static void SubeTodo(string dir) {
    Sube(dir, false);
    foreach (var f in Directory.GetFiles(dir)) Sube(f, false);
    foreach (var d in Directory.GetDirectories(dir)) SubeTodo(d);
  }

  static Orden Responde(Info i, uint type) {
    var o = new Orden { Type = type, ConnectionKey = i.ConnectionKey, TransferKey = i.TransferKey, CorrelationVector = i.CorrelationVector, RequestKey = i.RequestKey };
    o.StructSize = (uint)Marshal.SizeOf(o);
    return o;
  }
  static string Ruta(Info i) { return Marshal.PtrToStringUni(i.NormalizedPath); }
  static void Vale(Info i, uint type) {
    IntPtr p = Marshal.AllocHGlobal(16);
    Marshal.WriteInt64(p, 0, 16); Marshal.WriteInt64(p, 8, 0);
    var o = Responde(i, type);
    int hr = CfExecute(ref o, p);
    if (hr < 0) Visto.Enqueue("  CfExecute(" + type + "): 0x" + hr.ToString("X8"));
    Marshal.FreeHGlobal(p);
  }
  static void Borrar(IntPtr info, IntPtr datos) {
    var i = Marshal.PtrToStructure<Info>(info);
    Visto.Enqueue("borrar " + Ruta(i));
    Vale(i, 6);
  }
  static void Mover(IntPtr info, IntPtr datos) {
    var i = Marshal.PtrToStructure<Info>(info);
    int flags = Marshal.ReadInt32(datos, 8);
    Visto.Enqueue("mover " + Ruta(i) + " -> " + Marshal.PtrToStringUni(Marshal.ReadIntPtr(datos, 16)) + " (" + flags + ")");
    Vale(i, 7);
  }
  static void Datos(IntPtr info, IntPtr datos) {
    var i = Marshal.PtrToStructure<Info>(info);
    long desde = Marshal.ReadInt64(datos, 16), cuanto = Marshal.ReadInt64(datos, 24);
    Visto.Enqueue("bajar " + Ruta(i) + " " + desde + "+" + cuanto);
    IntPtr b = Marshal.AllocHGlobal((int)cuanto), p = Marshal.AllocHGlobal(40);
    for (int k = 0; k < cuanto; k++) Marshal.WriteByte(b, k, (byte)'n');
    Marshal.WriteInt64(p, 0, 40); Marshal.WriteInt64(p, 8, 0); Marshal.WriteIntPtr(p, 16, b); Marshal.WriteInt64(p, 24, desde); Marshal.WriteInt64(p, 32, cuanto);
    var o = Responde(i, 0);
    int hr = CfExecute(ref o, p);
    if (hr < 0) Visto.Enqueue("  CfExecute(0): 0x" + hr.ToString("X8"));
    Marshal.FreeHGlobal(p); Marshal.FreeHGlobal(b);
  }

  public static void PonCarpeta(string id, string path) { var g = new Guid(id); Ve(SHSetKnownFolderPath(ref g, 0, IntPtr.Zero, path), "SHSetKnownFolderPath"); }
}
