; Instalador de Raíz (Inno Setup 6.7). Desde la raíz del repositorio:
;   ISCC.exe "/DAppVersion=1.2.3" "/DBinDir=target\release" "/Odist" installer\raiz.iss

#define Repo "https://github.com/Albeiro999/Desinstalador-prueba"
#define AppGuid "A9C71637-4777-479D-A9A1-D8D85AA96070"
; Las dos marcas que pone Raíz: la segunda se ve desde otra sesión de Windows.
#define Mutexes "RaizEnMarcha,Global\RaizEnMarcha"
; Windows solo admite números en los datos de versión: «1.0.0-beta.1» se queda en «1.0.0».
#define NumVersion Pos("-", AppVersion) ? Copy(AppVersion, 1, Pos("-", AppVersion) - 1) : AppVersion

[Setup]
; No cambiar nunca: es como Windows reconoce que Raíz ya está instalado.
AppId={{{#AppGuid}}
AppName=Raíz
AppVersion={#AppVersion}
AppPublisher=Raíz
AppPublisherURL={#Repo}
AppSupportURL={#Repo}/issues
AppUpdatesURL={#Repo}/releases
AppMutex={#Mutexes}
VersionInfoVersion={#NumVersion}
VersionInfoProductName=Raíz
VersionInfoProductTextVersion={#AppVersion}
VersionInfoCompany=Raíz
VersionInfoDescription=Raíz
VersionInfoCopyright=MIT License
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DefaultDirName={autopf}\Raiz
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
UninstallDisplayName=Raíz
UninstallDisplayIcon={app}\raiz.exe
ChangesAssociations=yes
; Los datos de cada cuenta se borran a propósito (ver [Code]).
UsedUserAreasWarning=no
SourceDir=..
OutputBaseFilename=Raiz-instalador
SetupIconFile=crates\raiz-gui\assets\raiz.ico
WizardStyle=modern dynamic
; Dibujos de tools\arte, uno por tamaño de pantalla.
WizardImageFile=installer\arte\claro-202.png,installer\arte\claro-336.png,installer\arte\claro-534.png
WizardImageFileDynamicDark=installer\arte\oscuro-202.png,installer\arte\oscuro-336.png,installer\arte\oscuro-534.png
WizardSmallImageFile=installer\arte\icono-58.png,installer\arte\icono-97.png,installer\arte\icono-159.png
; Sin esta línea, en oscuro sale el dibujo de Inno.
WizardSmallImageFileDynamicDark=installer\arte\icono-58.png,installer\arte\icono-97.png,installer\arte\icono-159.png
Compression=lzma2/max
SolidCompression=yes
ShowLanguageDialog=auto

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Messages]
; El botón de esa página es «Instalar», no «Siguiente».
en.SelectTasksLabel2=Choose what you want, then click Install.
; El español de Inno trata de usted y Raíz, de tú: se cambian las frases que se llegan a ver.
es.WizardSelectDir=Elige la carpeta
es.SelectDirDesc=¿Dónde instalamos [name]?
es.SelectDirLabel3=[name] se instalará en esta carpeta.
es.SelectDirBrowseLabel=Pulsa Siguiente para seguir. Para elegir otra carpeta, pulsa Examinar.
es.DirExists=Esta carpeta ya existe:%n%n%1%n%n¿Instalar ahí de todas formas?
es.WizardSelectTasks=Elige qué más hacer
es.SelectTasksDesc=¿Quieres algo más?
es.SelectTasksLabel2=Marca lo que quieras y pulsa Instalar.
es.InstallingLabel=Espera mientras se instala [name] en tu equipo.
es.FinishedLabel=[name] ya está en tu equipo. Búscala en el menú Inicio cuando la necesites.
es.FinishedLabelNoIcons=[name] ya está en tu equipo.
es.ClickFinish=Pulsa Finalizar para salir.
es.ExitSetupMessage=La instalación no ha terminado. Si sales ahora, no se instalará.%n%n¿Salir?
es.SetupAppRunningError=%1 está abierta.%n%nCiérrala y pulsa Aceptar para seguir, o Cancelar para salir.
es.UninstallAppRunningError=%1 está abierta.%n%nCiérrala y pulsa Aceptar para seguir, o Cancelar para salir.
es.ConfirmUninstall=¿Quieres quitar %1 de tu equipo?
es.UninstallStatusLabel=Espera mientras se quita %1 de tu equipo.
es.UninstalledAll=%1 se ha quitado de tu equipo.
es.UninstalledMost=%1 se ha quitado, pero quedan algunas cosas. Puedes borrarlas a mano.

[CustomMessages]
en.OpenNow=Open Raíz now
es.OpenNow=Abrir Raíz ahora
en.MenuTask=Add "Uninstall with Raíz" to the File Explorer right-click menu
es.MenuTask=Añadir «Desinstalar con Raíz» al botón derecho del Explorador
en.MenuVerb=Uninstall with Raíz
es.MenuVerb=Desinstalar con Raíz
en.KeptQuestion=Raíz still keeps, just in case, things you removed. Delete them too?%n%nIf you leave them, you can get them back by installing Raíz again.%n%nIf you delete them, they are gone for good.
es.KeptQuestion=Raíz aún guarda por si acaso cosas que quitaste. ¿Borrarlas también?%n%nSi las dejas, podrás devolverlas instalando Raíz otra vez.%n%nSi las borras, es para siempre.

[Tasks]
Name: "desktop"; Description: "{cm:CreateDesktopIcon}"
Name: "menu"; Description: "{cm:MenuTask}"

[Files]
Source: "{#BinDir}\raiz.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\raiz-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENCIAS-DE-TERCEROS.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Raíz"; Filename: "{app}\raiz.exe"
Name: "{autodesktop}\Raíz"; Filename: "{app}\raiz.exe"; Tasks: desktop

[Registry]
Root: HKLM; Subkey: "Software\Classes\exefile\shell"; Flags: uninsdeletekeyifempty; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\exefile\shell\Raiz"; ValueType: string; ValueData: "{cm:MenuVerb}"; Flags: uninsdeletekey; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\exefile\shell\Raiz"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\raiz.exe"",0"; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\exefile\shell\Raiz"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\exefile\shell\Raiz\command"; ValueType: string; ValueData: """{app}\raiz.exe"" --target ""%1"""; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\exefile\shell\Raiz"; Flags: deletekey dontcreatekey; Tasks: not menu
Root: HKLM; Subkey: "Software\Classes\lnkfile\shell"; Flags: uninsdeletekeyifempty; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\lnkfile\shell\Raiz"; ValueType: string; ValueData: "{cm:MenuVerb}"; Flags: uninsdeletekey; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\lnkfile\shell\Raiz"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\raiz.exe"",0"; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\lnkfile\shell\Raiz"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\lnkfile\shell\Raiz\command"; ValueType: string; ValueData: """{app}\raiz.exe"" --target ""%1"""; Tasks: menu
Root: HKLM; Subkey: "Software\Classes\lnkfile\shell\Raiz"; Flags: deletekey dontcreatekey; Tasks: not menu

[Run]
Filename: "{app}\raiz.exe"; Description: "{cm:OpenNow}"; Flags: postinstall nowait skipifsilent runascurrentuser

[Code]
var
  MenuSynced: Boolean;

// En silencio nadie puede contestar «cierra Raíz»: se sale con código 1 sin tocar nada.
function InitializeSetup: Boolean;
begin
  Result := not (WizardSilent and CheckForMutexes('{#Mutexes}'));
end;

// Un programa en marcha no se puede abrir para escribir.
function CliRunning: Boolean;
begin
  Result := False;
  if FileExists(ExpandConstant('{app}\raiz-cli.exe')) then
  try
    TFileStream.Create(ExpandConstant('{app}\raiz-cli.exe'), fmOpenReadWrite or fmShareDenyNone).Free;
  except
    Result := True;
  end;
end;

// raiz-cli no pone marca y, abierta, el desinstalador la dejaría en el disco diciendo que todo fue bien.
function InitializeUninstall: Boolean;
begin
  Result := not (UninstallSilent and CheckForMutexes('{#Mutexes}'));
  while Result and CliRunning do
    Result := not UninstallSilent and
      (MsgBox(FmtMessage(SetupMessage(msgUninstallAppRunningError), ['Raíz']), mbError, MB_OKCANCEL) = IDOK);
end;

// El menú también se pone y se quita desde los ajustes de Raíz: al actualizar manda cómo esté ahora.
procedure SyncMenuTask;
begin
  MenuSynced := True;
  if not RegKeyExists(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#AppGuid}}_is1') or
    (ExpandConstant('{param:TASKS}{param:MERGETASKS}') <> '') then
    Exit;
  if RegKeyExists(HKLM, 'Software\Classes\exefile\shell\Raiz') then
    WizardSelectTasks('menu')
  else
    WizardSelectTasks('!menu');
end;

function HasContent(const Dir: String): Boolean;
var
  Item: TFindRec;
begin
  Result := False;
  if not FindFirst(Dir + '\*', Item) then
    Exit;
  try
    repeat
      Result := (Item.Name <> '.') and (Item.Name <> '..');
    until Result or not FindNext(Item);
  finally
    FindClose(Item);
  end;
end;

procedure DeleteData(const Dir: String);
var
  Code: Integer;
begin
  if not DirExists(Dir) or DelTree(Dir, True, True, True) then
    Exit;
  // DelTree no llega a las rutas largas que puede haber en lo guardado; rd, con \\?\, sí. Ninguno sigue enlaces.
  Exec(ExpandConstant('{sys}\cmd.exe'), '/d /c rd /s /q "\\?\' + Dir + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if DirExists(Dir) then
    Log('No se pudo borrar del todo: ' + Dir);
end;

// Solo los archivos que escribe Raíz: en esas carpetas manda cada usuario, y esto corre como administrador.
procedure DeleteSettings(const Roaming, Local: String);
begin
  DeleteFile(Roaming + '\Raiz\settings.json');
  DeleteFile(Roaming + '\Raiz\settings.json.tmp');
  RemoveDir(Roaming + '\Raiz');
  DeleteFile(Local + '\Raiz\raiz.log');
  DeleteFile(Local + '\Raiz\raiz.old.log');
  RemoveDir(Local + '\Raiz');
end;

// Raíz pudo usarse con otra cuenta de administrador: se miran todas las del equipo.
procedure DeleteProfileData;
var
  Profiles: TArrayOfString;
  Profile: String;
  I: Integer;
begin
  DeleteSettings(ExpandConstant('{userappdata}'), ExpandConstant('{localappdata}'));
  if not RegGetSubkeyNames(HKLM, 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList', Profiles) then
    Exit;
  for I := 0 to GetArrayLength(Profiles) - 1 do
    // Solo cuentas de personas: locales o de dominio (S-1-5-21) y de Entra (S-1-12-1).
    if ((Pos('S-1-5-21-', Profiles[I]) = 1) or (Pos('S-1-12-1-', Profiles[I]) = 1)) and
      RegQueryStringValue(HKLM, 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\' + Profiles[I], 'ProfileImagePath', Profile) and
      (Profile <> '') then
      DeleteSettings(Profile + '\AppData\Roaming', Profile + '\AppData\Local');
end;

// Sin la página de confirmación, el botón de las tareas ya instala y debe decirlo.
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID <> wpSelectTasks then
    Exit;
  WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
  if not MenuSynced then
    SyncMenuTask;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Store: String;
  Keep: Boolean;
begin
  if CurUninstallStep <> usPostUninstall then
    Exit;
  // Los ajustes de Raíz también pueden crear el menú: se quita aunque no lo pusiera el instalador.
  RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\exefile\shell\Raiz');
  RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\lnkfile\shell\Raiz');
  DeleteProfileData;

  Store := ExpandConstant('{commonappdata}\Raiz');
  // En «red» hay algo si Raíz se cerró de golpe mientras quitaba un programa.
  Keep := HasContent(Store + '\quarantine') or HasContent(Store + '\red');
  if Keep and not UninstallSilent then
    Keep := SuppressibleMsgBox(CustomMessage('KeptQuestion'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) <> IDYES;
  if not Keep then
    DeleteData(Store);
end;
