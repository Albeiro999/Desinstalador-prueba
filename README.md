# Raíz

[Español](#español) · [English](#english)

---

## Español

**Raíz** es un desinstalador gratuito y de código abierto para Windows. Quita un programa y después busca y elimina todos los restos que puede **demostrar** que le pertenecen.

![Cómo funciona Raíz](docs/imagenes/00-como-funciona.png)

![Pantalla principal](docs/screenshots/programs.png)

### Qué hace

1. Lanza el desinstalador oficial del programa (o lo omite si está roto).
2. Busca los restos que dejó: archivos y carpetas, accesos directos del menú Inicio y del escritorio, registro, asociaciones de archivos, COM y menús contextuales, servicios, tareas programadas, entradas del PATH y programas de inicio.
3. Te los muestra para que revises, y lo que quitas va a una cuarentena reversible.

### Por qué es distinto

- **Pruebas, no parecidos.** Cada resto trae la prueba de por qué es del programa. La confianza es alta, media o baja; solo los de confianza **alta** vienen marcados.
- **Cuarentena reversible.** Nada se borra de golpe: se guarda 7 días y puedes restaurarlo.
- **No toca lo protegido.** Carpetas y claves de Windows, ni nada que use otro programa instalado. Te enseña qué excluyó y por qué.
- **Correlación en el tiempo.** Lo que se creó a la vez que el programa ayuda a detectar adware que venía incluido.
- **Información para decidir:** tamaño, último uso, RAM en uso e inicio automático.
- **Desinstalación por lotes.**
- **Modo cazador:** arrastra un acceso directo o haz clic en una ventana para encontrar su programa.
- **Modo demo** para probar sin riesgo.

![Revisión de restos](docs/screenshots/wizard.png)

### Descarga

Descarga el último `Raiz-<versión>-windows-x64.zip` desde [GitHub Releases](https://github.com/Albeiro999/Desinstalador-prueba/releases). `raiz.exe` necesita permisos de administrador. Como el ejecutable no está firmado, SmartScreen puede avisar: pulsa «Más información» y «Ejecutar de todas formas». Verifica el archivo con el `.sha256` incluido.

### Uso

**Interfaz gráfica** (`raiz.exe`): Preparar → Desinstalar → Buscar restos → Revisar → Listo.

**Línea de comandos** (`raiz-cli`):

```text
raiz-cli list
raiz-cli scan Firefox
raiz-cli uninstall Firefox --dry-run
raiz-cli uninstall 7-Zip --silent --yes
raiz-cli uninstall Spotify --medium --permanent
raiz-cli quarantine list
raiz-cli quarantine restore <id>
raiz-cli quarantine delete <id>
raiz-cli quarantine purge
```

Opciones de `uninstall`: `--silent`, `--yes`, `--dry-run`, `--permanent` (sin cuarentena) y `--medium` (incluye también los de confianza media).

![Cuarentena](docs/screenshots/quarantine.png)

### Modo demo

`raiz --demo` y `raiz-cli --demo list` usan un Windows simulado: no tocan nada real y funcionan también en Linux.

### Compilar desde el código

Necesitas Rust estable (rustup, ≥ 1.85).

```text
cargo build --release
```

Para compilar para Windows desde Linux: `rustup target add x86_64-pc-windows-gnu`, instala `mingw-w64` y ejecuta `cargo build --release --target x86_64-pc-windows-gnu`.

### Cómo funciona

```text
Programa elegido
   |
   v
Anclas (carpeta de instalación, entrada de desinstalación, MSI, Store...)
   |
   v
Desinstalador oficial
   |
   v
Búsqueda: archivos -> accesos directos -> registro -> clases (COM, extensiones)
          -> servicios -> tareas -> PATH / inicio
   |
   v
Evidencias --> confianza (alta / media / baja)
   |
   v
Reglas de seguridad (protegido / compartido => excluido, con motivo)
   |
   v
Revisión del usuario --> Cuarentena (restaurable) --> vaciado a los 7 días
```

Detalles en [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md).

### Garantías de seguridad

- Las reglas de seguridad se aplican al buscar y otra vez justo antes de quitar.
- Nunca se tocan carpetas raíz, Windows, carpetas de sistema en Program Files, carpetas `Microsoft` de los datos de programa, claves de nivel alto del registro ni paquetes de Microsoft Store.
- Lo compartido con otros programas instalados queda excluido y se muestra.
- Por defecto se quita a cuarentena; el borrado permanente es opcional (`--permanent`).

### Preguntas frecuentes

**¿Libera RAM?** Solo si el programa estaba funcionando en segundo plano; Raíz te muestra la RAM en uso para que lo sepas.

**¿Libera espacio al instante?** No: lo que va a cuarentena sigue ocupando disco hasta que se vacía (a los 7 días o con `quarantine purge`).

**¿Puedo deshacer?** Sí, mientras esté en cuarentena.

### Licencia

[MIT](LICENSE).

---

## English

**Raíz** is a free, open-source uninstaller for Windows. It removes a program and then every leftover it can **prove** belongs to it.

![Main window](docs/screenshots/programs-light-en.png)

### What it does

1. Runs the program's official uninstaller (or skips it if broken).
2. Looks for what was left behind: files and folders, Start menu and desktop shortcuts, registry, file associations, COM and context menus, services, scheduled tasks, PATH entries and startup entries.
3. Shows them for review; what you remove goes to a reversible quarantine.

### Why it is different

- **Evidence, not resemblance.** Every leftover carries the proof of why it belongs to the program. Confidence is high, medium or low; only **high** is pre-selected.
- **Reversible quarantine**, kept 7 days, restorable.
- **Never touches protected items:** Windows folders and keys, or anything shared with another installed program. It shows what it excluded and why.
- **Time correlation:** things created together with the program help catch bundled adware.
- **Information to decide:** size, last used, RAM in use and autostart.
- **Batch uninstall.**
- **Hunter mode:** drag a shortcut or click a window to find its program.
- **Demo mode** to try it risk-free.

![Review](docs/screenshots/wizard.png)

### Download

Get the latest `Raiz-<version>-windows-x64.zip` from [GitHub Releases](https://github.com/Albeiro999/Desinstalador-prueba/releases). `raiz.exe` needs administrator rights. The executable is unsigned, so SmartScreen may warn: click "More info" then "Run anyway". Verify the zip with the included `.sha256`.

### Usage

**GUI** (`raiz.exe`): Preparar (Prepare) → Desinstalar (Uninstall) → Buscar restos (Find leftovers) → Revisar (Review) → Listo (Done).

**CLI** (`raiz-cli`):

```text
raiz-cli list
raiz-cli scan Firefox
raiz-cli uninstall Firefox --dry-run
raiz-cli uninstall 7-Zip --silent --yes
raiz-cli uninstall Spotify --medium --permanent
raiz-cli quarantine list
raiz-cli quarantine restore <id>
raiz-cli quarantine delete <id>
raiz-cli quarantine purge
```

`uninstall` options: `--silent`, `--yes`, `--dry-run`, `--permanent` (skip quarantine) and `--medium` (also include medium confidence).

![Quarantine](docs/screenshots/quarantine.png)

### Demo mode

`raiz --demo` and `raiz-cli --demo list` use a simulated Windows: nothing real is touched, and it also runs on Linux.

### Build from source

You need stable Rust (rustup, >= 1.85).

```text
cargo build --release
```

To cross-compile from Linux: `rustup target add x86_64-pc-windows-gnu`, install `mingw-w64`, then `cargo build --release --target x86_64-pc-windows-gnu`.

### How it works

```text
Chosen program
   |
   v
Anchors (install dir, uninstall entry, MSI, Store...)
   |
   v
Official uninstaller
   |
   v
Scan: files -> shortcuts -> registry -> classes (COM, extensions)
      -> services -> tasks -> PATH / startup
   |
   v
Evidence --> confidence (high / medium / low)
   |
   v
Safety rules (protected / shared => excluded, with reason)
   |
   v
User review --> Quarantine (restorable) --> purge after 7 days
```

See [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md) (Spanish).

### Safety guarantees

- Safety rules run during the scan and again right before removal.
- Never touched: root folders, Windows, system folders inside Program Files, `Microsoft` folders in program data, top-level registry keys, Microsoft Store packages.
- Anything shared with other installed programs is excluded and shown.
- Quarantine by default; permanent deletion is opt-in (`--permanent`).

### FAQ

**Does it free RAM?** Only if the program was running in the background; Raíz shows RAM in use so you know.

**Does it free disk space immediately?** No: quarantined items keep using disk until purged (after 7 days or via `quarantine purge`).

**Can I undo?** Yes, while the items are in quarantine.

### License

[MIT](LICENSE).
