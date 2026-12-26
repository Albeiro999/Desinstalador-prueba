# Cómo funciona Raíz

[Read this in English](HOW-IT-WORKS.md)

Raíz quita un programa y lo que dejó repartido por el equipo. Para no llevarse nada que no toca sigue una regla: **pruebas, no parecidos**. Cada cosa que encuentra lleva escrito por qué cree que es de ese programa, y solo se marca sola la que está demostrada.

## Qué pasa cuando quitas un programa

1. **Toma nota.** Antes de tocar nada apunta la carpeta del programa, sus archivos `.exe`, cuándo se instaló y si arranca con Windows. Después de desinstalar ya no se podría saber.
2. **Usa su desinstalador.** Es el del propio programa y es el que mejor lo conoce. Raíz espera a que termine de verdad: sigue a los ayudantes que abre y no se queda esperando al navegador o al lanzador que deje abierto.
3. **Busca los restos** en los sitios de la tabla de abajo.
4. **Te los enseña.** Un resumen con pocos grupos, y al desplegarlos cada ruta con su «¿Por qué?».
5. **Los quita y los guarda.** Todo se mueve a una carpeta de Raíz, de donde puede volver a su sitio con un botón.

Si el desinstalador ya no existe o no funciona, **Quitar sin su desinstalador** hace los mismos pasos menos el segundo.

Las **apps de la Store** las quita Windows, pero se guarda una copia de las que trae de fábrica, por si creas otra cuenta, y también la de cualquier app que tuviera una cuenta ya borrada. Si nadie más la usa, Raíz borra esa copia. Las cuentas que crees después no traerán la app: se instala gratis desde la Store. Si la usa otra cuenta del equipo, sus archivos se quedan, y te lo dice.

## Dónde busca

| Sitio | Qué encuentra |
|---|---|
| Archivos de programa, AppData, ProgramData, Documentos y carpetas `.algo` | Carpetas del programa o de su fabricante |
| Menú Inicio y escritorio | Accesos directos que lo abren, y los iconos de los juegos |
| Registro | Sus ajustes, su entrada en la lista de programas, `App Paths` y los datos que guardó Windows Installer |
| Tipos de archivo y botón derecho | Extensiones asociadas, opciones del menú y componentes COM |
| Arranque | Entradas de inicio, servicios y tareas programadas |
| Red | Reglas del cortafuegos para sus archivos |
| Variable PATH | Carpetas suyas |
| Navegadores | Los conectores que instaló para Chrome, Edge o Firefox |
| Lo que Windows apunta aparte | Iconos de la bandeja, permisos de cámara y micrófono, gráficos preferidos, barra de juegos, informes de cuelgues, orígenes del Visor de eventos, «Abrir con» y rastros de uso |

## Qué cuenta como prueba

| En pantalla | Cuándo | ¿Se marca sola? |
|---|---|---|
| **Es suyo** | Está en su carpeta, apunta a ella, ejecuta un archivo suyo, lo apuntó Windows al instalarlo, se llama igual que el programa o que su carpeta, o es donde se sabe que guarda sus cosas | Sí |
| **Parece suyo** | El nombre es corto o corriente, solo coincide la primera palabra, o se creó a la vez que el programa | No |
| **No es seguro** | El nombre se parece y no hay nada más | No |

Un nombre igual no siempre basta. `Google\Chrome` no es de «Chrome Remote Desktop», la carpeta de Blender 3.6 no es de Blender 4.1 y la de «Foo Beta» no es de «Foo».

Y hay programas que usan otro nombre: Visual Studio Code guarda sus ajustes en `Code` y «Logitech G HUB» en `LGHUB`. Raíz lo saca de cómo se llaman su carpeta y su ejecutable y, para los más conocidos, de una lista. Una prueba instala más de cien programas a la vez y comprueba que cada uno encuentra todo lo suyo y ninguno enseña nada de otro.

## Lo que nunca toca

- **Windows**, sus carpetas y sus claves.
- **Lo que usa otro programa instalado.** Se queda en su sitio y Raíz te dice cuál es.
- **Las carpetas compartidas**, como las de complementos de audio, o la de un fabricante con más programas dentro.
- **Tus carpetas.** La de usuario, Documentos, Descargas, OneDrive o AppData nunca se quitan. Dentro solo propone la del propio programa y, si está en Documentos, sin marcar.
- **Lo tuyo.** Partidas guardadas, notas, proyectos, marcadores, contraseñas, servidores, correo, mensajes, carteras y documentos salen en su propia sección, sin marcar. También lo que hiciste con él: las escenas de OBS, los perfiles de un Stream Deck o tus pinceles. Raíz conoce más de ciento cincuenta sitios donde los programas guardan cosas así. Si decides quitarlos se guardan hasta que los borres tú, salvo que en **Ajustes** hayas activado «Borrar para siempre». Si al lado hay una caché grande, de las que el programa vuelve a hacer solo, esa sí se marca, aparte.
- **Lo que no puede leer.** Un permiso denegado, un disco que no está o una ruta rara significan «no se sabe», y entonces no se propone.

Las reglas se comprueban al buscar y otra vez justo antes de quitar.

## Cómo se deshace

Lo quitado va a `C:\ProgramData\Raiz\quarantine\<código>`:

```text
manifest.json   qué se quitó, de dónde y en qué estado está
files\          archivos y carpetas
reg\            claves del registro y servicios
tasks\          tareas programadas
```

Esa carpeta solo la pueden abrir Windows y los administradores del equipo.

- Cada paso se anota **antes** de darlo. Si se va la luz a mitad de camino, lo que falta se puede devolver igual.
- Al devolver nunca se pisa nada más nuevo. Si reinstalaste el programa y ya tiene otros ajustes, los de ahora se quedan y los antiguos siguen guardados.
- A los 7 días, o los que elijas, Raíz avisa y lo borra la siguiente vez que la abras, con un día de margen. Lo que guardó otra cuenta del equipo espera a que Raíz se abra desde ella.
- El espacio se libera cuando se borra lo guardado. Mientras tanto Raíz lo cuenta aparte.

El punto de restauración es otra red, y es de Windows: devuelve todo el sistema a como estaba. Windows hace uno al día como mucho, y a veces dice que lo ha hecho y no es verdad: Raíz lo comprueba y te lo cuenta.

Hay dos cosas que no se pueden deshacer: los archivos temporales de **Limpieza** y todo lo que quites con el borrado definitivo de **Ajustes**. En los dos casos se avisa antes.

## Las demás páginas

**Sobras de programas que ya no están.** Accesos directos, entradas de arranque, tareas, servicios y entradas de la lista de programas que apuntan a algo que ya no existe. También las carpetas de programas que Windows recuerda haber abierto y que ya no están; esas nunca se marcan solas.

**Archivos temporales.** Una lista cerrada de sitios. En las carpetas temporales solo entra lo que lleva 7 días sin cambios, no está en uso y no lo nombra nada que tenga que ejecutarse. Si aparece un documento, va aparte y sin marcar.

**Arranque.** Usa los mismos interruptores que Windows: lo que apagues aquí sale apagado también en el Administrador de tareas (o en el Programador de tareas, si es una tarea) y se puede volver a encender. El programa que ya esté abierto sigue abierto hasta que lo cierres. Los servicios solo se enseñan.

**Lo que ocupa.** Raíz mide la carpeta del programa. Si no sabe dónde está, usa lo que declaró su instalador.

**Último uso.** Sale de lo que Windows apunta cuando abres un programa. Si Windows no lo sabe, Raíz pone «Sin datos» y no lo cuenta como olvidado.

## Permisos

Raíz pide permisos de administrador porque muchos programas se instalan para todo el equipo. A cambio se protege de que otro programa la engañe: antes de mover o borrar comprueba que la carpeta es la que dice ser y la sujeta para que nadie la cambie por otra, y no se fía de los enlaces que no puso un administrador. Los desinstaladores que son solo de un usuario se ejecutan con los permisos de ese usuario.

Se conecta a Internet para una sola cosa: preguntar a GitHub si hay una versión nueva, una vez al día. No envía nada sobre tu equipo y se apaga en **Ajustes**.

## Lo que deja Raíz en tu equipo

| Dónde | Qué |
|---|---|
| `%APPDATA%\Raiz` | Tus ajustes |
| `%LOCALAPPDATA%\Raiz` | El archivo de registro, para saber qué pasó si algo falla |
| `C:\ProgramData\Raiz` | Lo guardado por si acaso y el historial |

Su desinstalador se lo lleva todo. Si aún hay algo guardado por si acaso, te pregunta antes.

## Lo que no hace

No quita por su cuenta controladores ni componentes de Windows, no «limpia el registro» en general y no promete acelerar el equipo. Esas cosas rompen más de lo que arreglan. Si un controlador trae su propio desinstalador, como los de NVIDIA, sale en la lista y lo decides tú.

Tampoco manda en lo que hace el desinstalador de cada programa. Algunos, como el de Notepad++, borran también los ajustes y tus notas si se les pide que no pregunten. Contra eso Raíz pone una red: antes de abrirlo en silencio guarda lo tuyo, sin copiarlo ni ocupar más sitio, y si el desinstalador lo borra lo devuelve a donde estaba. Si no lo puede guardar, no lo abre. Con sus ventanas es distinto: ahí te pregunta él, y vale lo que le contestes.

Y avisa. Si en la carpeta del programa hay partidas, notas o documentos tuyos, o los guarda una app de la Store (Windows borra sus datos al quitarla), te lo dice antes y te abre la carpeta para que los copies. Cuando quitas varios a la vez, ese lo deja para que lo hagas aparte.

## Cómo se prueba

El motor trabaja contra una descripción de Windows (registro, archivos y servicios) que en las pruebas se sustituye por un Windows simulado. Así se comprueban casos difíciles: programas que comparten carpeta, cortes de luz en cada paso, discos llenos o archivos abiertos por otro programa.

Además, con cada cambio GitHub abre Raíz en un Windows de verdad, instala programas conocidos, los quita y comprueba qué queda y que lo devuelto está igual. Las reglas completas están en el [diseño de la 1.0](dev/diseno-1.0.md).
