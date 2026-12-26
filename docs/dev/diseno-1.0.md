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
| Rotos | Se desinstalan mal / Hard to uninstall |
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

**«Falta» quiere decir que Windows responde “no existe”** (`FileSystem::missing`) y que la carpeta más cercana que sí existe se puede abrir. Acceso denegado, unidad ausente, un enlace a algo que no está, un error de red o cualquier otra cosa es «no se sabe» y no se propone.

Una ruta solo se juzga si es absoluta con letra de unidad, no le quedan `%VARIABLES%` sin resolver, no es de red, no tiene nombres cortos `~1`, no está en una carpeta protegida (Windows, Defender, Office…) ni en `WindowsApps`, y la raíz de su unidad existe. Fuera de la unidad del sistema, la confianza baja a media (puede ser un disco externo). Además:

- Las variables de un usuario (`%APPDATA%`, `%LOCALAPPDATA%`, `%USERPROFILE%`, `%TEMP%`, `%USERNAME%`, `%OneDrive%`) solo se resuelven en lo que es de ese usuario. En HKLM, en lo común a todos, en servicios y en tareas de otra cuenta no se juzga.
- Una ruta sin extensión se prueba también con `.exe`, `.com`, `.bat` y `.cmd`. Una ruta sin comillas cortada en un espacio y sin extensión de programa no se juzga.
- Lo que viene de `WOW6432Node` ve `Program Files (x86)` donde pone `Program Files`: solo falta si faltan las dos.
- Las tareas que se ejecutan con contraseña guardada no se proponen aquí: no se podrían devolver. Si son restos de un programa que se desinstala, solo se desactivan.

| Qué | Condición | Confianza |
|---|---|---|
| Entrada Run | su ejecutable falta. `rundll32` se juzga por su DLL; otros intérpretes y nombres sin ruta no se juzgan | alta |
| Acceso directo (menú Inicio, escritorio, Inicio) | su destino es un programa (`.exe .com .bat .cmd .scr`) y falta, y Windows tampoco lo encuentra (`System::resolve_shortcut`) | alta |
| Tarea programada | tiene acciones y faltan todas | alta |
| Servicio de tipo programa | falta el ejecutable y también su carpeta | alta; si la carpeta existe, media |
| `App Paths` | falta el ejecutable | alta |
| Entrada de desinstalación | faltan el desinstalador y la carpeta; si no dice su carpeta, también el archivo de su icono | alta; media si la única prueba es una sola carpeta que falta |
| Entrada de PATH | falta la carpeta y también la del programa entero; solo dentro de `Program Files`, `ProgramData` y `AppData\Local\Programs` | media |
| Accesos a documentos («Ayuda», «Manual») y carpetas del menú Inicio | se van con los accesos de su programa, y la carpeta solo si queda vacía | alta |
| Rastros de uso | el ejecutable que nombran falta | solo dentro de un «fantasma» |

No se juzgan: entradas de `RunOnce`; accesos directos de Windows Installer (llevan su propia etiqueta y se reparan solos); entradas de desinstalación de Windows Installer, con `BundleCachePath` o `BundleProviderKey`, con `SystemComponent` = 1 o de componentes que usan otros programas; ni accesos directos hechos en otro equipo.

**Accesos directos de otro equipo.** OneDrive copia el escritorio y el menú entre equipos. Un `.lnk` lleva dentro el nombre del equipo donde se hizo (`TrackerDataBlock`): si no es este, no se juzga; si está dentro de OneDrive y no lo lleva, tampoco. Si su destino está fuera de `C:`, el número de serie del disco tiene que coincidir con el que guarda el acceso.

**Fantasmas.** Windows recuerda programas que se ejecutaron, y las referencias muertas de arriba nombran a otros. Todo se agrupa por la carpeta donde vivía el programa, así todas sus sobras llevan el mismo nombre. Si la ruta falta y ningún programa instalado encaja, es un fantasma. Los rastros sueltos solo se enseñan si el fantasma dejó además una carpeta o una clave. Con su nombre se buscan carpetas en `Program Files`, `ProgramData` y `AppData`, y claves en `Software`, con las reglas de nombre exacto de siempre. Nunca pasan de confianza media: decide el usuario. No se crean fantasmas de ejecutables que estaban en Temp, Descargas, Escritorio o Windows, ni de nombres genéricos (`setup`, `uninstall`, `update`...), ni solo porque los recuerde el servicio de actividad (BAM). No es un fantasma si:

- otro rastro, acceso directo, entrada de arranque o programa abierto con el mismo nombre de archivo o la misma descripción apunta a algo que sí existe (se movió o se actualizó);
- en su carpeta queda otro `.exe`;
- alguna de las listas de programas (todas las entradas de desinstalación, también las ocultas y las de otros usuarios, y las apps de la Store de todos los usuarios) no se pudo leer entera: entonces no hay ningún fantasma.

Una carpeta de un fantasma se descarta si encaja (aunque sea en parte) con cualquier programa instalado o app de la Store, si hay un programa abierto dentro, si algo vivo apunta a ella, si está protegida, o si algo de dentro cambió después de la última vez que se usó el programa o en los últimos 90 días (con 7 días de margen tras ese último uso). También se descarta si sus claves dicen dónde está ahora un programa vivo. Con otro usuario en el equipo cuyo registro no se puede leer, no se propone nada de `Program Files`, `ProgramData` ni HKLM.

**Otra vez antes de quitar.** Entre buscar y pulsar pueden pasar horas. Justo antes de quitar se vuelve a buscar todo con las mismas reglas; si ha vuelto a la vida, se salta y se dice.

### Restos de un programa (`scan/`)

Se toma nota antes de desinstalar (`Anchors`: carpetas, ejecutables, fecha, familia de la Store, interruptores de arranque y quién vive dentro) y se busca después. Además de carpetas, registro, accesos directos, servicios, tareas y PATH:

- **Cortafuegos**: las reglas cuyo programa está en su carpeta.
- **Windows Installer**: lo que guardó del producto. Si la entrada no dice dónde está instalado, su carpeta sale de los componentes que apuntó Windows (`msi.rs`).
- **Apps de la Store**: `Remove-AppxPackage` solo la quita de una cuenta. Los archivos siguen mientras Windows la tenga apuntada para otra, aunque esa cuenta ya no exista, o venga de fábrica. Si no la tiene nadie más con perfil en el equipo (`inventory::others_have`; ante la duda, sí), se repite con `-AllUsers`: a la primera Windows la suelta y a la segunda borra los archivos. `ScanReport::left_bytes` dice cuánto queda en el disco, y `shared`, si es porque la usa otra cuenta; entonces tampoco se ofrece nada que sea de todo el equipo (`ExcludeReason::OtherAccount`).
- **Lo que Windows apunta aparte** (`scan/traces.rs`): iconos de la bandeja, permisos, gráficos preferidos, barra de juegos, orígenes de eventos, depuradores y volcados, reproducción automática, conectores de navegadores, informes de cuelgues, «Abrir con» y UserAssist. Solo con la ruta completa de un archivo suyo. Lo que solo lleva el nombre del `.exe` (`Tracing`, `RADAR`) queda en confianza media, y no se propone si el nombre es corriente, es de Windows o lo tiene otro programa.

De quién es cada cosa (`names.rs`, `scan/ajeno_tests.rs`):

- La carpeta del desinstalador o del icono solo cuenta si es del programa: no la de Java o Python, ni la del desinstalador común de un fabricante.
- Si lo declarado es la carpeta del fabricante y el producto está dentro, vale la de dentro.
- Una versión distinta, una beta, la primera palabra o una palabra corriente nunca bastan para marcar.
- Muchos guardan lo suyo con otro nombre (`signs.rs`): el de su carpeta (`LGHUB`), el de su ejecutable (`Code`) o uno que hay que saberse, en la lista `KNOWN`. Ahí se apunta también lo que usan varios (`?`, no se marca solo) y lo que se llama igual y es de otro (`!`). `scan/populares_tests.rs` instala a la vez más de cien programas: cada uno encuentra todo lo suyo y ninguno enseña nada de otro.
- Una carpeta que se llama como otro programa, dentro de la de este (la `PuTTY` de WinSCP), es una pieza suya solo si se ve al otro, con su ejecutable, en otro sitio; con dos versiones, a las dos (`safety::contains_other_program`).
- Un tipo de archivo que abre otro programa pierde solo el verbo que se le añadió. Una clave que además nombra la carpeta de otro programa se queda.
- Las carpetas comunes de complementos (VST, OBS…) no son de ninguno.

Lo del usuario (`personal.rs`) nunca se marca solo. Se reconoce por los nombres de dentro, sin abrir nada:

- La tabla `YOURS` dice dónde guarda cada programa lo que no se recupera, y `YOUR_KEYS` lo mismo en el registro (servidores de WinSCP o PuTTY, lo jugado en juegos pequeños de Unity). Lo que no está en la tabla se reconoce por carpetas y extensiones (`saves`, `.kdbx`, `wallet.dat`).
- Ante la duda se dice que sí: el coste es una casilla sin marcar. Lo que tienen todos sin haber hecho nada (ajustes, una caché) no cuenta.
- Las cachés de 10 MB o más que haya al lado, y los modelos de inteligencia artificial (`.gguf`), salen aparte y marcados (`Evidence::Cache`): lo del usuario se queda y los gigas se van.
- Lo que se iría con el propio desinstalador se mira antes (`Anchors::yours`): los datos de una app de la Store, que borra Windows, o lo que haya en la carpeta del programa. Se avisa, la tanda no lo toca y la línea de comandos pregunta si nadie más lo va a hacer. Los juegos de Steam no: Steam solo quita lo que descargó.
- **La red** (`rescue.rs`), para los desinstaladores en silencio, que no pueden preguntar: antes de abrirlo, cada archivo de una carpeta con cosas del usuario recibe un segundo nombre en `ProgramData\Raiz\red` (un enlace duro; en otra unidad se copia, hasta 2 GB) y se apuntan sus claves del registro. Al acabar, si falta algo suyo vuelve todo lo de esa carpeta, menos cachés y ejecutables; de la carpeta del programa, solo lo suyo. Sin red no se empieza (`rescue::Unsafe`). Si se corta a la mitad se recoge al abrir Raíz: `quarantine/faults.rs` lo prueba con un corte en cada operación. Con ventanas no se pone: pregunta el desinstalador y manda la respuesta.

### Deshacer (`quarantine.rs`)

- Cada paso se anota y se asegura en el disco antes de darlo. `quarantine/faults.rs` provoca un fallo, un corte de luz o un disco lleno en cada una de las operaciones y comprueba que nada de lo elegido se pierde.
- Al devolver no se pisa nada más nuevo, y mientras algo no haya vuelto su copia se queda y no caduca.
- Lo caducado se avisa y se borra a partir de un día después, solo desde la cuenta que lo guardó: cada una tiene sus días.
- Una entrada escrita por una versión más nueva de Raíz no se toca.
- El punto de restauración lo hace Windows, uno al día como mucho, y a veces dice que sí y no está. Después de pedirlo se mira en su lista (`platform::point_made`). Si la protección del sistema está apagada se respeta: Raíz lo dice y ofrece encenderla.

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

No sigue enlaces ni uniones. Lo que esté en uso se salta (nunca se deja para el reinicio). `%TEMP%` solo vale si su última carpeta se llama `Temp` o `Tmp` y no es una carpeta personal; y solo va marcada de serie si es la normal (`AppData\Local\Temp` del usuario o `Windows\Temp`).

- **Todo o nada.** Cada elemento de primer nivel se borra entero o no se toca. Se salta si algún archivo suyo está en uso (`System::files_in_use`) o no se pudo mirar, si hay un programa abierto dentro, o si lo nombra algo que aún tiene que ejecutarse: `PendingFileRenameOperations`, `Run`, `RunOnce`, una tarea o un servicio.
- **Edad** (`FileSystem::last_touched`): lo más nuevo entre creado, modificado y movido, de él y de todo lo de dentro. Lo que no se puede leer o tiene fecha futura no se propone. Se vuelve a mirar justo antes de borrar. 7 días en temporales, volcados e informes; 30 en instaladores de controladores.
- **Lo tuyo también aparece en Temp.** Un elemento con documentos (`doc docx docm xls xlsx xlsm ppt pptx pptm odt ods odp rtf pdf psd ai dwg dxf sv$ asd wbk xar one pst ost kdbx`) o con cosas personales (`personal::inspect`) va en su propia fila, sin marcar, y si se elige se guarda por si acaso en vez de borrarse.

### Último uso (`usage.rs`)

Tres respuestas: «se usó hace X», «no se usa desde X, según Windows» y «sin datos». La última nunca cuenta como «sin usar».

- Fuentes: UserAssist, el servicio de actividad (BAM) y `Windows\Prefetch\<EXE>-*.pf`.
- Si Windows tiene apagado el seguimiento (`Start_TrackProgs` = 0) o lo último que recuerda UserAssist es de hace más de 30 días, todo es «sin datos».
- Las rutas de volumen (`\Device\HarddiskVolume3\…`) se traducen con la tabla real de unidades; si no se conoce, no se usa.
- Las aplicaciones web de Chrome y Edge (`--uninstall-app-id=`) no son el navegador: su única carpeta es `Web Applications\_crx_<id>` y su uso, «sin datos».
- La carpeta del desinstalador no cuenta como carpeta de un programa si otro la declara como suya.

**Un programa con otros dentro** (Steam y sus juegos) se mide restando a los demás, y su carpeta nunca se borra. Al ir a desinstalarlo se avisa de quién vive dentro (`Anchors::guests`): su desinstalador puede llevárselos.

### Quién está delante de la pantalla

Raíz trabaja con permisos de administrador. Si los da otra cuenta, el proceso es de esa cuenta, pero el registro (`HKCU`), las carpetas, los temporales, las apps de la Store y el último uso tienen que ser los de quien mira la pantalla: el dueño del Explorador (`sys/session.rs`). Lo que se quitó de `HKCU` solo se devuelve a la misma cuenta.

### Nadie engaña a Raíz

Raíz borra con permisos de administrador en carpetas donde escribe cualquier programa. Reglas:

- **Carpetas sujetas** (`sys/guard.rs`). Antes de mover, copiar o borrar se sigue la ruta sin fiarse de los enlaces que no puso un administrador, se abre la carpeta de forma que nadie pueda cambiarla y se comprueba con Windows que es la que tenía que ser.
- **La carpeta de Raíz** (`ProgramData\Raiz`) solo la abren SYSTEM y los administradores. Lo que haya puesto otra cuenta se ignora. Las rutas guardadas no pueden salir de su entrada, y devolver algo pasa por las mismas reglas que quitarlo.
- **Al reiniciar** solo se deja pendiente lo que está donde solo escriben los administradores.
- **Una sola Raíz** cambia cosas a la vez (candado en su carpeta).
- **Desinstaladores de un solo usuario** (HKCU): se ejecutan con los permisos del usuario. Si piden los de administrador, se les dan cuando su archivo está en `Program Files`; si no, se pregunta enseñando qué archivo es.
- **Programas de Windows** (`schtasks`, `powershell`, `explorer`) siempre por su ruta completa, y ningún texto de fuera dentro de una orden.
- **Botón derecho** («Desinstalar con Raíz», `menu.rs`): lo ponen el instalador o Ajustes en `Software\Classes\{exefile,lnkfile}\shell\Raiz`, para todo el equipo si Raíz está en `Program Files` y si no solo para quien la usa. Lo quitan Ajustes y el desinstalador. En los `.url` no se pone: `AppliesTo` no puede mirar a dónde llevan, y saldría en todas las webs guardadas.
- **Lo que llega de fuera** (menú del Explorador, arrastrar, línea de órdenes): una sola ruta local que exista y acabe en `.exe`, `.lnk` o `.url` (los iconos de los juegos). Solo elige el programa; nunca quita nada por sí misma.
- **Soltar en la ventana** (`dropfiles.rs`) usa `WM_DROPFILES`: Windows no deja arrastrar por OLE desde el Explorador, que no tiene permisos de administrador, hasta un programa que sí los tiene.

## CLI

`raiz-cli` en español o inglés según Windows (`--lang es|en` para elegir). La ayuda va en los dos idiomas. Órdenes: `list`, `scan`, `uninstall`, `quarantine list|restore|delete|purge`, `orphans [--remove]`, `clean [--yes]`, `startup [on|off <id>]`, `history`. Todas con `--json` donde tenga sentido, `--demo` y códigos de salida estables: 0 bien, 1 error, 2 cancelado.

## Calidad

- El motor entero se prueba en Linux con un Windows simulado; las capas de Windows, en Windows de verdad (CI).
- CI instala programas reales, los quita con Raíz, comprueba que no queda nada y que recuperar los restos los devuelve.
- La interfaz se abre en CI con los tres motores gráficos.
- Instalador (Inno Setup, español e inglés) y versión portátil. SHA-256 y procedencia firmada de todo.
