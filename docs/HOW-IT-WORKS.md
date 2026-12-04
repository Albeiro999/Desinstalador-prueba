# Cómo funciona Raíz

Principio: **pruebas, no parecidos**. Un resto solo se marca por defecto si hay una prueba directa o un nombre exacto y distintivo.

## Anclas

Son los puntos de partida desde los que se busca:

- La entrada del programa en «Agregar o quitar programas» (desinstalación).
- La carpeta de instalación.
- El registro de Windows Installer (código de producto MSI).
- La familia de paquete en Microsoft Store.
- El nombre del programa y el fabricante.

## Tipos de evidencia

| Evidencia | Significado |
|---|---|
| UninstallEntry | Es la entrada de desinstalación del programa |
| IsInstallDir / InsideInstallDir | Es la carpeta de instalación, o está dentro |
| ReferencesInstallDir | Un valor del registro o un comando apunta a la carpeta |
| ShortcutTarget | Un acceso directo apunta al programa |
| ServiceBinary | El ejecutable del servicio está en la carpeta del programa |
| TaskCommand | La tarea programada ejecuta un archivo del programa |
| ExactName | El nombre coincide exactamente |
| VendorAndProduct | Carpeta o clave del fabricante más nombre del producto |
| CreatedWithInstall | Creado a la vez que la carpeta del programa (ventana de 10 minutos) |
| PartialName | El nombre se parece, sin más pruebas |
| EmptyAfterCleanup | Quedará vacía al quitar el resto |
| MsiProductCode | Registro de Windows Installer del producto |
| ProgIdOfProgram / ClsidOfProgram | Tipo de archivo (ProgID) o componente COM (CLSID) del programa |
| StoreFamily | Datos de la app de Microsoft Store |
| UsageTrace | Rastro de uso de Windows (MuiCache, compatibilidad) que nombra al programa |

## Reglas de confianza

- **Alta:** hay una prueba directa (dentro de la carpeta, referencia a ella, acceso directo, servicio o tarea que ejecutan archivos del programa...) o un nombre exacto y distintivo. Se marca por defecto.
- **Media:** indicios que no bastan solos: carpeta creada a la vez que la instalación (±10 minutos), nombre exacto pero corto o que es solo la primera palabra (`vlc` de «VLC media player»), carpeta de un fabricante cuyo nombre es la marca (`Zoom`), acceso directo roto con el nombre del programa, o lo que arranca desde una carpeta de confianza media (hereda su confianza). No se marca por defecto; la CLI la incluye con `--medium`.
- **Baja:** solo un parecido parcial de nombre (el nombre contiene o está contenido en el del programa). No se marca por defecto.
- **Documentos** nunca pasa de media: ahí viven archivos del usuario.
- **Carpeta de instalación fuera de lo normal** (por ejemplo `D:\Cosas\Programa`, fuera de Program Files, AppData o ProgramData) y sin el nombre del programa: media, no alta.

## Lo que nunca se toca

- Windows, Program Files y las demás carpetas del sistema, enteras o por dentro cuando son de Windows.
- Rutas con trucos: `..`, puntos o espacios al final (`C:\Windows.`) y nombres cortos (`PROGRA~1`) se traducen antes de comprobarlas; si un nombre corto no se puede traducir, la ruta se trata como protegida.
- Los perfiles de usuario y todo lo que cuelga directamente de ellos (Documentos, Escritorio, Descargas, OneDrive, proyectos), de cualquier usuario. Una carpeta de instalación dentro de un perfil solo vale en `AppData` o en una carpeta `.algo`.
- Una carpeta que contiene la de otro programa instalado, o una subcarpeta con el nombre exacto de otro programa instalado.
- Al mover a la cuarentena: si la carpeta no se puede renombrar y dentro hay enlaces o archivos de la nube, no se mueve (no habría copia completa). Si la copia del registro no se puede leer entera, la clave no se borra.
- Al restaurar: nunca se pisan valores, servicios o tareas que se hayan vuelto a crear después.

## Qué se busca

Archivos y carpetas, accesos directos (menú Inicio, escritorio), registro, asociaciones de archivos, COM y extensiones de menú contextual, servicios, tareas programadas, entradas del PATH y programas de inicio.

## Motivos de exclusión

Lo excluido no se toca y se muestra con su motivo:

- **Protegido:** carpeta o clave de Windows o del sistema (raíces, Windows, carpetas de sistema en Program Files, carpetas `Microsoft` de datos, claves de nivel alto del registro, paquetes de Microsoft Store, la propia cuarentena y los ajustes de Raíz).
- **Compartido con otro programa:** otro programa instalado lo usa.
- **DLL compartida:** archivo registrado en SharedDLLs por varios programas.

Las reglas se aplican al buscar y otra vez justo antes de quitar.

## Cuarentena

Cada operación crea una carpeta propia:

```text
ProgramData\Raiz\quarantine\<id>\
    manifest.json   registro de lo quitado y su estado
    files\          archivos y carpetas movidos
    reg\            claves y valores del registro exportados
    tasks\          definiciones de tareas programadas
```

`manifest.json` guarda el programa, la fecha, los elementos, su tamaño y estado, lo que permite restaurar. Se puede restaurar (`quarantine restore`), borrar (`delete`) o vaciar (`purge`); se vacía sola a los 7 días por defecto. El espacio en disco solo se libera al vaciar.
