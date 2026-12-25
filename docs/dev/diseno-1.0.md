# Raíz 1.0: diseño

Documento de trabajo de la versión 1.0. Describe qué hace, cómo se ve y las reglas que no se rompen.

## Intención

Raíz la usa gente que quiere recuperar espacio y quitar programas que ya no usa, sin saber qué es el registro. La 0.1 quitaba un programa con sus restos. La 1.0 tiene que responder a tres preguntas nada más abrirse: **qué tengo, qué me sobra y qué dejé a medias**, y quitarlo todo sin miedo porque se puede deshacer.

Reglas que no cambian:

1. **Pruebas, no parecidos.** Nada se marca solo sin una prueba concreta, y la prueba se enseña.
2. **Todo se puede deshacer** salvo los archivos temporales, que se avisan como definitivos.
3. **Si no se sabe, no se toca.** Ante un error de lectura, un permiso denegado, una unidad que no está o una ruta rara, el elemento no se propone.
4. Las reglas de seguridad se comprueban al buscar y otra vez justo antes de actuar.
5. Raíz nunca se cierra en silencio y siempre encuentra cómo dibujarse (cadena de motores gráficos de la 0.1.1).

No entra en la 1.0: desinstalar controladores, «limpiar el registro» en general, optimizar Windows, quitar componentes de Windows, vigilar instalaciones.

## Imagen

**Idea:** cada programa es una planta y lo que esparce por el equipo son sus raíces. El dibujo no es adorno: enseña datos.

- **Semilla:** el icono real del programa, a ras de suelo.
- **Raíz:** cuanto más honda, más espacio ocupa. El suelo tiene capas y cada frontera es un tamaño (100 MB, 1 GB, 10 GB): las capas son la escala.
- **Hojas:** verdes si se usa, amarillas si hace meses, seca si más de 6 meses, tocón si el programa está roto.
- **Raíces sin planta:** los restos huérfanos.
- Cada programa tiene siempre el mismo dibujo (sale de su nombre).

**Colores.** Oscuro: humus (marrón con color, no negro) `#231A14`, barra lateral `#1B1410`, superficies `#2E231B`, líneas `#43352A`, texto crema `#F1E8D8`, secundario `#BBAA95`, acento verde brote, polen `#EDB544` para avisos, hierro `#E8705A` para peligro. Claro: liquen `#EEF2E8`, tarjetas blancas, texto `#1F2A1C`, acento hoja `#3C7A22`. La tierra del jardín es tierra en los dos temas.

**Letra.** Bricolage Grotesque en títulos y cifras grandes, Figtree en el resto, JetBrains Mono en rutas. Iconos Phosphor. Si falta una letra (chino, árabe...), Windows la pone.

**Movimiento.** Las raíces crecen al abrir y al buscar; al terminar se arrancan. 120–180 ms en el resto. Interruptor «Reducir movimiento», activado de serie si Windows lo tiene activado. En reposo no se redibuja nada.

## Pantallas

Barra lateral con seis sitios: **Inicio, Programas, Limpieza, Arranque, Historial, Ajustes**. Por debajo de 1100 px se queda en iconos.

- **Inicio.** Frase con lo importante («47 programas ocupan 38,4 GB; 12 llevan más de 6 meses sin abrirse»), espacio libre del disco, el jardín con los programas más pesados y tres hallazgos: los que no usas, restos huérfanos, arranque y temporales.
- **Programas.** Tabla con cabecera que ordena, filtros con recuento, buscador, desinstalar al pasar el ratón, casillas para el lote, panel de detalle solo si hay algo elegido (con el retrato de la planta y «Ver sus raíces»).
- **Asistente.** A la izquierda la planta en su tierra; a la derecha el paso: preparar, desinstalar, buscar (cada hallazgo enciende una punta y se lista en vivo), revisar (al pasar por un resto se enciende su raíz) y hecho (la planta sale con sus raíces, contador de lo recuperado y espacio libre antes y después).
- **Ver sus raíces.** La misma búsqueda, solo de lectura, en un programa instalado.
- **Lote.** Progreso por programa, saltar el actual, parar.
- **Limpieza.** Dos partes: *Restos huérfanos* (de programas que ya no están) y *Archivos temporales*.
- **Arranque.** Lo que arranca con Windows, con interruptor reversible, a qué programa pertenece y si está roto.
- **Historial.** Lo que hay en cuarentena (restaurar o vaciar) y todo lo que se quitó alguna vez, con el total liberado.
- **Ajustes.** Idioma, tema, movimiento, cuarentena, aviso de versión nueva, menú del Explorador, acerca de.

Atajos: Ctrl+F buscar, Ctrl+K paleta (programas y acciones), F5 actualizar, Esc volver, flechas/Espacio/Intro en la lista. Aviso si se cierra la ventana en mitad de una operación.

## Funciones nuevas del motor

### Restos huérfanos (`orphans.rs`)

Busca referencias muertas y rastros de programas que ya no están. Devuelve un `ScanReport` como el de siempre: mismas pruebas, misma revisión y misma cuarentena.

**«Falta» quiere decir que Windows responde “no existe”** (`ERROR_FILE_NOT_FOUND` o `ERROR_PATH_NOT_FOUND`). Acceso denegado, unidad ausente, error de red o cualquier otra cosa es «no se sabe» y no se propone.

Una ruta solo se juzga si: es absoluta con letra de unidad, no le quedan `%VARIABLES%` sin resolver, no es de red, no tiene nombres cortos `~1` sin resolver, no está dentro de Windows ni de `WindowsApps`, y la raíz de la unidad existe. Si no es la unidad del sistema, la confianza baja a media (puede ser un disco externo).

| Qué | Condición | Confianza |
|---|---|---|
| Entrada Run (HKCU, HKLM, WOW64) | su ejecutable falta. `rundll32` se juzga por su DLL; `cmd`, `powershell`, `msiexec`... y nombres sin ruta no se juzgan | alta |
| Acceso directo (menú Inicio, escritorio, inicio automático) | su destino falta; sin destino (anunciados, carpetas virtuales) no se juzga | alta |
| Tarea programada (no `\Microsoft\`) | tiene acciones Exec y faltan todas | alta |
| Servicio de tipo programa (no controladores) | falta el ejecutable y también su carpeta | alta; si la carpeta existe, media |
| `App Paths` | falta el ejecutable | alta |
| Entrada de desinstalación | el desinstalador y la carpeta faltan | alta |
| Entrada de PATH | falta la carpeta | media |
| Rastros (MuiCache, Compatibility Assistant, Layers) | el ejecutable que nombran falta | alta, solo dentro de un «fantasma» |

**Fantasmas.** Windows recuerda programas que se ejecutaron (MuiCache guarda ruta, nombre y empresa; también UserAssist, BAM y Compatibility Assistant). Si la ruta falta y ningún programa instalado encaja, es un fantasma: «OldApp, usado por última vez en marzo de 2023». Con su nombre se buscan carpetas en `Program Files`, `ProgramData`, `AppData` y claves `Software\...` con las mismas reglas de nombre exacto de siempre. Nunca pasan de confianza media: el usuario decide. No se crean fantasmas de ejecutables que estaban en Temp, Descargas, Escritorio, Windows o de nombres genéricos (`setup.exe`, `uninstall.exe`, `update.exe`...).

Una carpeta de un fantasma se descarta si encaja (aunque sea en parte) con cualquier programa instalado o app de la Store, si hay un proceso abierto dentro, si algo vivo (arranque, servicio, tarea, acceso directo) apunta a ella o si está protegida.

### Archivos temporales (`cleanup.rs`)

Se borran para siempre y se avisa. Tiene su propia lista cerrada de sitios; nunca acepta rutas de fuera.

| Categoría | Qué | De serie |
|---|---|---|
| Temporales del usuario y de Windows | elementos de primer nivel de `%TEMP%` y `Windows\Temp` sin cambios en 7 días (se mira lo más nuevo de dentro) | marcado |
| Volcados e informes de errores | `CrashDumps\*.dmp`, `Minidump\*.dmp`, `MEMORY.DMP`, `LiveKernelReports`, WER | marcado |
| Cachés de gráficos | `D3DSCache`, `NVIDIA\DXCache`, `NVIDIA\GLCache`, `AMD\DxCache` | sin marcar |
| Caché de navegadores | solo carpetas de caché, con el navegador cerrado | sin marcar |
| Papelera | tamaño y vaciado por la API de Windows | sin marcar |
| Instaladores viejos en Descargas | `.exe`/`.msi` con nombre de instalador y más de 90 días. **Van a la cuarentena** | sin marcar |

No sigue enlaces ni uniones. Lo que esté en uso se salta (nunca se programa para el reinicio). `%TEMP%` solo vale si su última carpeta se llama `Temp` o `Tmp` y no es una carpeta personal.

### Arranque (`startup.rs`)

Lista Run (HKCU, HKLM, WOW64), las dos carpetas de Inicio y las tareas al iniciar sesión. Desactivar escribe el mismo valor que el Administrador de tareas en `Explorer\StartupApproved\{Run,Run32,StartupFolder}` (12 bytes; primer byte par = activado, impar = desactivado, y la fecha). Las tareas se cambian con `schtasks /Change /ENABLE|/DISABLE`. Los servicios se enseñan, pero no se cambian.

### Historial (`history.rs`)

`ProgramData\Raiz\history.json`. Cada limpieza deja: fecha, tipo, programa, versión, número de restos, bytes que quitó el desinstalador, bytes que quitó Raíz, si fue definitiva, si se restauró. Sobrevive a vaciar la cuarentena. Al estrenar la 1.0 se importan las entradas que ya hubiera en la cuarentena.

### Otros

- `Anchors.size_before`: lo que ocupaba el programa antes de desinstalar, para dar el total de verdad.
- Espacio libre real del disco antes y después.
- La búsqueda avisa de cada hallazgo (`ScanEvent::Found`), no solo de la fase.
- Iconos a 64 px, con el ejecutable principal como respaldo; apps de la Store con icono, tamaño y último uso.
- Aviso de versión nueva: una petición HTTPS al día a `api.github.com` (sin datos del usuario), se puede apagar, nunca en demo ni en pruebas. Solo avisa y abre la página: no descarga ni ejecuta nada.
- Menú del Explorador opcional: «Desinstalar con Raíz» en `.exe` y `.lnk` (`HKCU\Software\Classes\SystemFileAssociations`), se quita desde Ajustes.
- Raíz se reconoce a sí misma y no se ofrece para desinstalarse a medias.

## Calidad

- El motor entero se prueba en Linux con un Windows simulado; las capas de Windows, en Windows de verdad (CI).
- CI instala programas reales, los quita con Raíz, comprueba que no queda nada y que restaurar los devuelve.
- La interfaz se abre en CI con los tres motores gráficos.
- Instalador (Inno Setup, español e inglés) y versión portátil. SHA-256 de todo.
