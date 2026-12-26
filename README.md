<div align="center">

<img src="crates/raiz-gui/assets/raiz.png" width="116" alt="">

# Raíz

**Quita los programas de raíz: el programa y todo lo que dejó por el equipo.**

Gratis y de código abierto, para Windows 10 y 11.

### [⬇ Descargar Raíz](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-instalador.exe)

[Versión sin instalar](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-portable.zip) · [Todas las versiones](https://github.com/Albeiro999/Desinstalador-prueba/releases) · [Read this in English](README.en.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/es/demo-dark.webp">
  <img src="docs/img/es/demo-light.webp" width="860" alt="Raíz desinstala un programa: busca sus restos, los enseña como raíces bajo tierra y arranca la planta entera.">
</picture>

</div>

## Qué hace

Cuando desinstalas un programa, suele dejar cosas: carpetas, accesos directos rotos, tareas que siguen saltando, entradas en el registro. Raíz ejecuta su desinstalador y después busca todo eso, te lo enseña y lo quita.

<table>
<tr>
<td width="50%" valign="top">

**Ves qué te sobra nada más abrirla**<br>
Cuánto ocupan tus programas, cuáles llevan meses sin abrirse y qué dejaron los que ya quitaste. Cada programa es una planta: cuanto más honda la raíz, más ocupa.

</td>
<td width="50%" valign="top">

**Quitas uno o muchos a la vez**<br>
Marca los que quieras y Raíz los va quitando uno detrás de otro. Si uno se atasca, te lo saltas.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/es/home-dark.webp"><img src="docs/img/es/home-light.webp" alt="Pantalla de inicio con el jardín de programas"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/es/programs-dark.webp"><img src="docs/img/es/programs-light.webp" alt="Lista de programas con lo que ocupan y cuándo se usaron"></picture></td>
</tr>
<tr>
<td valign="top">

**Limpia lo que dejaron otros**<br>
Encuentra las sobras de programas que ya no están, aunque no los quitaras con Raíz, y los archivos temporales que ya no sirven.

</td>
<td valign="top">

**Apagas lo que arranca solo**<br>
Los programas que se abren con Windows, con un interruptor para cada uno. Si alguno es mejor dejarlo encendido, te lo dice.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/es/cleanup-dark.webp"><img src="docs/img/es/cleanup-light.webp" alt="Página de limpieza"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/es/startup-dark.webp"><img src="docs/img/es/startup-light.webp" alt="Página de arranque"></picture></td>
</tr>
</table>

Y además:

- **Clic derecho → «Desinstalar con Raíz»** sobre cualquier programa o acceso directo. También puedes arrastrarlo a la ventana (vale hasta el icono de un juego de Steam o de una app de la Store) o señalar un programa que esté abierto.
- **Programas que se desinstalan mal.** Si su desinstalador ya no funciona, Raíz los quita sin él.
- **Juegos de Steam, Epic o Ubisoft.** Se lo pide a su lanzador y espera a que termine.
- **Apps de la Microsoft Store**, también las que trae Windows. Al quitarlas, Windows se guarda una copia en el disco (la de Fotos puede pasar de 600 MB). Si nadie más usa la app en ese equipo, Raíz la borra también.
- **Historial** con todo lo que quitaste y el espacio que ganaste.
- En español y en inglés, con tema claro y oscuro, letra más grande y teclado o lector de pantalla.

## Por qué puedes fiarte

- **Pruebas, no parecidos.** Cada cosa que encuentra trae escrito por qué es de ese programa. Solo se marca sola la que está demostrada.
- **Se puede deshacer.** Lo que quita se guarda 7 días (o los que elijas) y lo devuelves con un botón, aunque se vaya la luz a mitad de camino. Los archivos temporales sí se borran para siempre, y te avisa antes.
- **Lo tuyo no se toca.** Partidas guardadas, notas, marcadores, contraseñas y documentos se enseñan aparte y nunca se marcan solos. Si se fueran a ir con el programa, te avisa antes. Y si su desinstalador las borra sin preguntar, Raíz las devuelve a su sitio.
- **Ni Windows ni otros programas.** Lo que usa otro programa se queda, y te dice cuál es.
- **Sin anuncios, sin cuentas y sin espiarte.** Raíz solo se conecta para preguntar a GitHub si hay una versión nueva, y lo puedes apagar.
- **Probada en Windows de verdad.** Antes de publicar cada versión, un Windows real instala programas conocidos, los quita con Raíz, comprueba que no queda nada y que lo devuelto está igual que antes.

## Instalar

1. Descarga **[Raiz-instalador.exe](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-instalador.exe)** y ábrelo.
2. Si Windows dice que «protegió su PC», pulsa **Más información** y luego **Ejecutar de todas formas**.
3. Pulsa **Siguiente** y después **Instalar**.

> **¿Por qué avisa Windows?** Porque Raíz es nueva y no lleva una firma de pago. No significa que haya encontrado nada malo. Si quieres comprobar que el archivo es el original, mira [cómo verificarlo](#comprobar-la-descarga).

¿Prefieres no instalar nada? Descarga **[Raiz-portable.zip](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-portable.zip)**, saca la carpeta del ZIP y abre `raiz.exe`.

## Preguntas

**¿Libera memoria?** Sitio en el disco, sí. Memoria RAM, solo si el programa estaba abierto o arrancaba con Windows: al quitarlo deja de gastarla, y si lo apagas en **Arranque**, desde la próxima vez que enciendas el equipo.

**¿Cuándo se libera el espacio?** Lo que borra el desinstalador del programa, al momento. Los restos que guarda Raíz por si acaso, pasados 7 días: te avisa al abrirla y los borra la siguiente vez que la abras, con un día de margen. O antes, si los vacías en **Historial**.

**¿Puedo recuperar un programa que quité?** Lo que quitó Raíz (sus ajustes, sus carpetas…), sí, desde **Historial**. El programa en sí hay que instalarlo otra vez, y lo que borre su propio desinstalador no vuelve.

**¿Por qué pide permisos de administrador?** Porque muchos programas se instalan para todo el equipo, y Windows no deja quitar esas cosas sin ese permiso.

**No encuentro «Desinstalar con Raíz» en el botón derecho.** En Windows 11 está dentro de **Mostrar más opciones**. Se activa y se quita en **Ajustes**.

**¿Cómo quito Raíz?** Como cualquier programa, desde la **Configuración** de Windows. No deja nada: si aún guarda cosas por si acaso, te pregunta si las borra o las deja. Si usas la versión sin instalar, lo explica su `LEEME.txt`.

**Algo ha fallado.** Cuéntalo en [Issues](https://github.com/Albeiro999/Desinstalador-prueba/issues) y adjunta el archivo de registro (**Ajustes → Archivo de registro**). Dice qué hizo Raíz y con qué programas, sin el nombre de tu cuenta.

## Para la línea de comandos

`raiz-cli.exe` viene con las dos versiones y hace lo mismo sin ventanas:

```text
raiz-cli list                              programas instalados
raiz-cli scan Firefox                      enseña sus restos, sin quitar nada
raiz-cli uninstall Firefox --dry-run       lo que haría
raiz-cli uninstall 7-Zip --silent --yes    desinstala sin preguntar
raiz-cli orphans                           sobras de programas que ya no están
raiz-cli clean                             archivos temporales
raiz-cli startup                           lo que arranca con Windows
raiz-cli quarantine list                   lo guardado por si acaso
raiz-cli history                           todo lo que quitó
```

Casi todas aceptan `--json`. Con `--demo` trabaja sobre un Windows simulado y no toca nada. `raiz-cli <orden> --help` explica cada una.

## Comprobar la descarga

En cada versión hay un `SHA256SUMS.txt`. En PowerShell:

```powershell
Get-FileHash .\Raiz-instalador.exe
```

Los archivos los compila GitHub a la vista de todos, y con [GitHub CLI](https://cli.github.com) puedes comprobar de qué código salieron:

```bash
gh attestation verify Raiz-instalador.exe --repo Albeiro999/Desinstalador-prueba
```

## Para programar

Está hecha en Rust, con [egui](https://github.com/emilk/egui). Con [rustup](https://rustup.rs) instalado:

```bash
cargo run -p raiz-gui -- --demo
```

`--demo` usa un Windows simulado: funciona también en Linux y no toca tu equipo.

| Carpeta | Qué hay |
|---|---|
| `crates/raiz-core` | El motor: inventario, búsqueda, cuarentena, limpieza y arranque |
| `crates/raiz-gui` | La interfaz (`raiz.exe`) |
| `crates/raiz-cli` | La línea de comandos (`raiz-cli.exe`) |
| `installer` | El instalador (Inno Setup) |
| `docs` | [Cómo funciona por dentro](docs/COMO-FUNCIONA.md) y el [diseño de la 1.0](docs/dev/diseno-1.0.md) |

## Licencia

[MIT](LICENSE). Las de los componentes que usa están en [LICENCIAS-DE-TERCEROS.txt](LICENCIAS-DE-TERCEROS.txt).
