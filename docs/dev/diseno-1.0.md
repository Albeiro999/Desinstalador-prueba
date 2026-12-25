# Raíz 1.0: diseño

Documento de trabajo de la versión 1.0: qué hace, cómo se ve y las reglas que no se rompen. Ya recoge las correcciones de la revisión independiente (uso, dibujo, competencia, publicación, Windows y borrado).

## Intención

Raíz la usa gente que quiere recuperar espacio y quitar programas que ya no usa, sin saber qué es el registro. La 0.1 quitaba un programa con sus restos. La 1.0 responde a tres preguntas nada más abrirse: **qué tengo, qué me sobra y qué dejé a medias**, y lo quita sin miedo porque lo que quita Raíz se puede recuperar.

Reglas que no cambian:

1. **Pruebas, no parecidos.** Nada se marca solo sin una prueba concreta, y la prueba se enseña.
2. **Lo que quita Raíz se puede recuperar.** Excepciones: los archivos temporales (se avisa de que es para siempre) y el modo definitivo de Ajustes. El programa en sí no vuelve: hay que instalarlo otra vez, y se dice.
3. **Si no se sabe, no se toca.** Ante un error de lectura, un permiso denegado, una unidad que no está o una ruta rara, el elemento no se propone.
4. **Lo tuyo es tuyo.** Partidas guardadas, marcadores, contraseñas, correo, mensajes, carteras y documentos nunca se marcan solos, van en su propia sección, y si el usuario los quita no caducan.
5. Las reglas de seguridad se comprueban al buscar y otra vez justo antes de actuar.
6. Raíz nunca se cierra en silencio y siempre encuentra cómo dibujarse.
7. **Las cifras dicen la verdad.** «Liberado» es solo lo que de verdad ha quedado libre. Lo guardado por si acaso aún ocupa, y se dice cuándo se libera.

No entra en la 1.0: desinstalar controladores, «limpiar el registro» en general, optimizar Windows, quitar componentes de Windows, programas portables, vigilar instalaciones.

## Palabras

| Nunca en pantalla | Se dice |
|---|---|
| Cuarentena | Guardado por si acaso / Kept just in case |
| Restos huérfanos | Sobras de programas que ya no están / Leftovers from programs that are gone |
| Eliminación forzada | Quitar sin su desinstalador / Remove without its uninstaller |
| Modo cazador | Señalar una ventana / Point at a window |
| Runtime | Lo usan otros programas / Used by other programs |
| Rotos | No se desinstalan bien / Can't uninstall properly |
| Confianza alta / media / baja | Es suyo / Parece suyo / No es seguro |
| PID, RAM, proceso | Está abierto |
| Lote | Varios a la vez |

Nada de «ninguna otra lo hace» ni de cifras que no se hayan medido.

## Imagen

**Idea:** cada programa es una planta y lo que esparce por el equipo son sus raíces. El dibujo enseña datos.

- **Semilla:** el icono real del programa, a ras de suelo.
- **Raíz:** cuanto más honda, más ocupa. Las capas de tierra son la escala: 100 MB, 1 GB, 10 GB.
- **Hojas:** verdes si se usa, amarillas si hace meses, seca si más de 6 meses, tocón si no se desinstala bien. Sin datos de uso, planta neutra.
- Cada programa tiene siempre el mismo dibujo (sale de su nombre).

**Colores.** Oscuro: humus (marrón, no negro). Claro: liquen. La tierra es tierra en los dos temas. Verde brote para actuar, polen para avisar, hierro para lo peligroso.

**Letra.** Bricolage Grotesque en títulos y cifras grandes, Figtree en el resto, JetBrains Mono en rutas. Iconos Phosphor. Lo que falte (chino, árabe...) lo ponen las fuentes de Windows.

**Movimiento.** Las raíces crecen al abrir y al buscar; al terminar la planta se arranca. 120–180 ms en el resto. «Reducir movimiento» viene como lo tenga Windows. En reposo no se redibuja nada.

## Pantallas

Barra lateral: **Inicio, Programas, Limpieza, Arranque, Historial, Ajustes**. Por debajo de 1100 px se queda en iconos. Desinstalar (uno o varios) se hace a pantalla completa, sin barra lateral, con la planta y su tierra a la izquierda.

- **Inicio.** «47 programas ocupan 38,4 GB». «12 llevan más de 6 meses sin abrirse, según Windows». Espacio libre del disco. El jardín, con los programas más pesados. Hallazgos en la capa más honda: para ganar espacio (los que no usas, temporales) y para ordenar (sobras, arranque).
- **Programas.** Tabla con cabecera que ordena, filtros con recuento, buscador, casillas, panel de detalle solo con algo elegido. Las filas no saltan mientras se mide. Los componentes que usan otros programas no salen de serie.
- **Asistente.** Preparar, desinstalar, buscar, revisar, listo. La revisión es una frase y unos pocos grupos en lenguaje normal; las rutas, al desplegar. Si no hay nada que revisar se pasa a «Listo».
- **Varios a la vez.** Progreso por programa, saltar el actual, parar. Al final dice qué dejó sin tocar por ser del usuario.
- **Limpieza.** *Archivos temporales* (para siempre) y *Sobras de programas que ya no están* (recuperables).
- **Arranque.** Lo que arranca con Windows, con interruptor que se puede deshacer. «Mejor dejarlo» en seguridad y controladores.
- **Historial.** Lo que hay guardado por si acaso (devolver o borrar) y todo lo que se quitó alguna vez, con el total liberado.
- **Ajustes.** Idioma, tema, tamaño de letra, movimiento, cuántos días guardar, borrado definitivo, aviso de versión nueva, menú del Explorador, acerca de.

Atajos: Ctrl+F buscar, F5 actualizar, Esc volver, Ctrl+1..6 páginas, flechas/Espacio/Intro en la lista. Si se cierra la ventana en mitad de una operación, pregunta.

Cada pantalla tiene su estado vacío, su estado de espera y su estado de error, distintos entre sí.

## Motor

Todo pasa por `Platform` (registro, archivos, sistema): el motor se prueba entero en Linux con un Windows simulado, y la demo usa el mismo código. Los textos que comparten interfaz y CLI están en `text.rs`.

### Arranque (`startup.rs`)

`entries(p, programs)` reúne, sin repetir y ordenado por nombre:

| Origen | Dónde | Interruptor |
|---|---|---|
| Run | HKCU y HKLM `SOFTWARE\Microsoft\Windows\CurrentVersion\Run`; HKLM `SOFTWARE\WOW6432Node\...\Run` | HKCU/HKLM `...\Explorer\StartupApproved\Run`; la de WOW64 usa `StartupApproved\Run32` en HKLM |
| Carpeta Inicio | `{start_menu}\Startup` (usuario, `common: false`) y `{common_start_menu}\Startup` (todos) | `StartupApproved\StartupFolder` en HKCU (usuario) o HKLM (todos); el valor se llama como el archivo |
| Tareas | `tasks::list_tasks` con disparador de inicio de sesión o arranque, fuera de `\Microsoft\` | `System::set_task_enabled` |
| Apps de la Store | `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\<familia>\<tarea>`, valor `State` | `State`: 0 y 1 desactivada, 2 activada; 3 y 4 las manda la empresa y no se cambian |
| Servicios | `SYSTEM\CurrentControlSet\Services`, `Start` = 2, `Type` con 0x10 o 0x20, ejecutable fuera de Windows y empresa que no sea Microsoft | solo se enseñan |

- `RunOnce` no se lista. Valores vacíos o sin nombre, tampoco. `desktop.ini`, tampoco.
- **StartupApproved**: 12 bytes `REG_BINARY`. Primer byte par (0x02, 0x06) = activado; impar (0x03, 0x07) = desactivado; sin valor = activado. Al desactivar se conserva lo que hubiera y se pone el bit 0, con la hora actual como FILETIME en los bytes 4..12. Al activar se quita el bit 0 y se ponen a cero los bytes 4..12. Después de escribir se vuelve a leer y, si no quedó, es un error.
- **Nombre**: la descripción del ejecutable (`System::file_info`) si dice algo; si no, el programa al que pertenece; si no, el nombre del valor. Para `rundll32`, `cmd`, `powershell`, `wscript`..., la descripción del intérprete no vale.
- **Programa**: el instalado cuya carpeta (validada con `scan::validate_with`) contiene el ejecutable; gana la más profunda. Las apps de la Store, por familia.
- **`missing`**: el ejecutable es una ruta absoluta con unidad y `fs.missing` responde que no existe. Si no se puede saber, `false`.
- **`keep`** («mejor dejarlo»): ejecutable dentro de Windows o de Windows Defender, o empresa de seguridad (Microsoft Defender, Avast, AVG, Avira, Bitdefender, ESET, F-Secure/WithSecure, Kaspersky, Malwarebytes, McAfee, Norton/Symantec/Gen Digital, Panda, Sophos, Trend Micro, Webroot) o de controladores (Realtek, NVIDIA, AMD/Advanced Micro Devices, Intel, Synaptics, ELAN, Conexant, Dolby, Qualcomm, Waves).
- El `id` es estable entre lecturas: origen + clave + nombre en minúsculas.

### Historial (`history.rs`)

`history.json` en la carpeta que contiene a `dirs.quarantine`. Es informativo: nunca se usa para decidir qué se borra.

- `add` lee, añade y escribe en un archivo nuevo que luego sustituye al viejo, con un `Mutex` estático para que dos hilos no se pisen. Máximo 2000 entradas (se van las más viejas).
- Un archivo ilegible se aparta como `history.dañado.json` y se empieza de nuevo: nunca impide quitar nada.
- `load` lo junta con la cuarentena, sin escribir: las entradas de la cuarentena que no estén en el historial se añaden (versiones 0.1); si la entrada de la cuarentena ya no existe → `Freed`; si se restauró → `Restored`; si sigue → `Kept`. Los borrados definitivos y los temporales son `Freed`. Lo último, primero.

### Aviso de versión nueva (`update.rs`)

`https_get("api.github.com", "/repos/<REPO>/releases/latest", 256 KiB)`. Solo cuenta si no es borrador ni versión de prueba y su número (`v1.2.3`) es mayor que `VERSION`, comparado por números. La dirección que se enseña tiene que empezar por `https://github.com/<REPO>/`; si no, se usa la página de versiones del proyecto. Cualquier otra respuesta es un error con texto normal. No descarga ni ejecuta nada, no manda datos del equipo, y se puede apagar.

### Sobras (`orphans.rs`)

Referencias muertas y rastros de programas que ya no están. Devuelve un `ScanReport` como el de siempre: mismas pruebas, misma revisión y misma cuarentena.

**«Falta» quiere decir que Windows responde “no existe”** (`FileSystem::missing`). Acceso denegado, unidad ausente, error de red o cualquier otra cosa es «no se sabe» y no se propone.

Una ruta solo se juzga si es absoluta con letra de unidad, no le quedan `%VARIABLES%` sin resolver, no es de red, no tiene nombres cortos `~1`, no está dentro de Windows ni de `WindowsApps`, y la raíz de su unidad existe. Fuera de la unidad del sistema, la confianza baja a media (puede ser un disco externo).

| Qué | Condición | Confianza |
|---|---|---|
| Entrada Run | su ejecutable falta. `rundll32` se juzga por su DLL; otros intérpretes y nombres sin ruta no se juzgan | alta |
| Acceso directo (menú Inicio, escritorio, Inicio) | su destino falta; sin destino no se juzga | alta |
| Tarea programada | tiene acciones y faltan todas | alta |
| Servicio de tipo programa | falta el ejecutable y también su carpeta | alta; si la carpeta existe, media |
| `App Paths` | falta el ejecutable | alta |
| Entrada de desinstalación | el desinstalador y la carpeta faltan | alta |
| Entrada de PATH | falta la carpeta | media |
| Rastros de uso | el ejecutable que nombran falta | solo dentro de un «fantasma» |

**Fantasmas.** Windows recuerda programas que se ejecutaron. Si la ruta falta y ningún programa instalado encaja, es un fantasma. Con su nombre se buscan carpetas en `Program Files`, `ProgramData` y `AppData`, y claves en `Software`, con las reglas de nombre exacto de siempre. Nunca pasan de confianza media: decide el usuario. No se crean fantasmas de ejecutables que estaban en Temp, Descargas, Escritorio o Windows, ni de nombres genéricos (`setup`, `uninstall`, `update`...).

Una carpeta de un fantasma se descarta si encaja (aunque sea en parte) con cualquier programa instalado o app de la Store, si hay un programa abierto dentro, si algo vivo apunta a ella o si está protegida.

### Archivos temporales (`cleanup.rs`)

Se borran para siempre y se avisa. Lista cerrada de sitios propia: nunca acepta rutas de fuera.

| Tipo | Qué | De serie |
|---|---|---|
| Temporales del usuario y de Windows | elementos de primer nivel de `%TEMP%` y `Windows\Temp` sin cambios en 7 días (se mira lo más nuevo de dentro) | marcado |
| Volcados e informes de errores | `CrashDumps`, `Minidump`, `MEMORY.DMP`, `LiveKernelReports`, WER | marcado |
| Instaladores de controladores ya usados | `C:\NVIDIA`, `C:\AMD`, `C:\Intel` con más de 30 días | marcado |
| Caché de navegadores | solo carpetas de caché, con el navegador cerrado | sin marcar |
| Caché de otros programas conocidos | lista cerrada, con el programa cerrado | sin marcar |
| Sombreadores de la tarjeta gráfica | `D3DSCache`, `NVIDIA\DXCache`, `NVIDIA\GLCache`, `AMD\DxCache` | sin marcar |
| Papelera | vaciado por la API de Windows | sin marcar |

No sigue enlaces ni uniones. Lo que esté en uso se salta (nunca se deja para el reinicio). `%TEMP%` solo vale si su última carpeta se llama `Temp` o `Tmp` y no es una carpeta personal.

## CLI

`raiz-cli` en español o inglés según Windows (`--lang es|en` para elegir). La ayuda va en los dos idiomas. Órdenes: `list`, `scan`, `uninstall`, `quarantine list|restore|delete|purge`, `orphans [--remove]`, `clean [--yes]`, `startup [on|off <id>]`, `history`. Todas con `--json` donde tenga sentido, `--demo` y códigos de salida estables: 0 bien, 1 error, 2 cancelado.

## Calidad

- El motor entero se prueba en Linux con un Windows simulado; las capas de Windows, en Windows de verdad (CI).
- CI instala programas reales, los quita con Raíz, comprueba que no queda nada y que recuperar los restos los devuelve.
- La interfaz se abre en CI con los tres motores gráficos.
- Instalador (Inno Setup, español e inglés) y versión portátil. SHA-256 y procedencia firmada de todo.
