<div align="center">

<img src="crates/raiz-gui/assets/raiz.png" width="116" alt="">

# Raíz

**Removes programs by the root: the program and everything it left around your PC.**

Free and open source, for Windows 10 and 11. *Raíz* is Spanish for *root*.

### [⬇ Download Raíz](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-instalador.exe)

[No-install version](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-portable.zip) · [All versions](https://github.com/Albeiro999/Desinstalador-prueba/releases) · [Leer en español](README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/en/demo-dark.webp">
  <img src="docs/img/en/demo-light.webp" width="860" alt="Raíz uninstalls a program: it looks for its leftovers, shows them as roots underground, and pulls out the whole plant.">
</picture>

</div>

## What it does

When you uninstall a program it usually leaves things behind: folders, broken shortcuts, tasks that keep firing, registry entries. Raíz runs the program's uninstaller, then finds all of that, shows it to you and removes it.

<table>
<tr>
<td width="50%" valign="top">

**See what you can do without, right away**<br>
How much space your programs take, which ones haven't been opened in months, and what the ones you removed left behind. Every program is a plant: the deeper the root, the more space it takes.

</td>
<td width="50%" valign="top">

**Remove one, or many at once**<br>
Tick the ones you want and Raíz removes them one after another. If one gets stuck, skip it.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/home-dark.webp"><img src="docs/img/en/home-light.webp" alt="Home page with the garden of programs"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/programs-dark.webp"><img src="docs/img/en/programs-light.webp" alt="List of programs with their size and when they were last used"></picture></td>
</tr>
<tr>
<td valign="top">

**Clean up after the others**<br>
It finds leftovers from programs that are gone, even if you didn't remove them with Raíz, and temporary files nobody needs any more.

</td>
<td valign="top">

**Turn off what starts on its own**<br>
The programs that open with Windows, with a switch for each one. If one is better left on, it tells you.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/cleanup-dark.webp"><img src="docs/img/en/cleanup-light.webp" alt="Clean-up page"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/startup-dark.webp"><img src="docs/img/en/startup-light.webp" alt="Startup page"></picture></td>
</tr>
</table>

And also:

- **Right-click → “Uninstall with Raíz”** on any program or shortcut. You can also drag it onto the window (even the icon of a Steam game or a Store app), or point at a program that is open.
- **Programs that are hard to uninstall.** If their uninstaller no longer works, Raíz removes them without it.
- **Steam, Epic or Ubisoft games.** It asks their launcher and waits until it is done.
- **Microsoft Store apps**, including the ones that come with Windows. When you remove them, Windows keeps a copy on the disk (the Photos one can be over 600 MB). If nobody else uses the app on that computer, Raíz deletes it too.
- **History** of everything you removed and the space you got back.
- In English and Spanish, with light and dark themes, larger text, and keyboard or screen reader support.

## Why you can trust it

- **Proof, not resemblance.** Everything it finds says why it belongs to that program. Only what is proven gets ticked on its own.
- **You can undo it.** What it removes is kept for 7 days (or as many as you choose) and one button puts it back, even if the power went out halfway. Temporary files are deleted for good, and it warns you first.
- **What is yours stays.** Saved games, notes, bookmarks, passwords and documents are shown separately and never ticked on their own. If they were about to go with the program, it warns you first. And if its uninstaller deletes them without asking, Raíz puts them back.
- **Not Windows, not other programs.** What another program uses stays, and it tells you which one.
- **No ads, no accounts, no spying.** Raíz only goes online to ask GitHub whether there is a new version, and you can turn that off.
- **Tested on a real Windows.** Before every version is published, a real Windows installs well-known programs, removes them with Raíz, and checks that nothing is left and that whatever is put back is the same as before.

## Install

1. Download **[Raiz-instalador.exe](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-instalador.exe)** and open it. It is in English if your Windows is.
2. If Windows says it “protected your PC”, click **More info** and then **Run anyway**.
3. Click **Next** and then **Install**.

> **Why does Windows warn me?** Because Raíz is new and doesn't carry a paid signature. It doesn't mean anything bad was found. To check that the file is the original, see [how to verify it](#check-the-download).

Rather not install anything? Download **[Raiz-portable.zip](https://github.com/Albeiro999/Desinstalador-prueba/releases/latest/download/Raiz-portable.zip)**, take the folder out of the ZIP and open `raiz.exe`.

## Questions

**Does it free memory?** Disk space, yes. RAM, only if the program was open or started with Windows: once you remove it, it stops using any, and if you turn it off in **Startup**, from the next time you turn on the PC.

**When is the space freed?** What the program's own uninstaller deletes, right away. The leftovers Raíz keeps just in case, after 7 days: it tells you when you open it and deletes them the next time, with a day's grace. Or sooner, if you empty them in **History**.

**Can I get back a program I removed?** What Raíz removed (its settings, its folders…), yes, from **History**. The program itself has to be installed again, and what its own uninstaller deletes does not come back.

**Why does it ask for administrator rights?** Because many programs are installed for the whole PC, and Windows won't let those be removed without them.

**I can't find “Uninstall with Raíz” in the right-click menu.** On Windows 11 it is under **Show more options**. You can turn it on and off in **Settings**.

**How do I remove Raíz?** Like any other program, from Windows **Settings**. It leaves nothing behind: if it still keeps things just in case, it asks whether to delete or leave them. If you use the version without installer, its `LEEME.txt` explains how.

**Something went wrong.** Tell us in [Issues](https://github.com/Albeiro999/Desinstalador-prueba/issues) and attach the log file (**Settings → Log file**). It says what Raíz did and with which programs, without your account name.

## On the command line

`raiz-cli.exe` comes with both versions and does the same without windows:

```text
raiz-cli list                              installed programs
raiz-cli scan Firefox                      show its leftovers, remove nothing
raiz-cli uninstall Firefox --dry-run       what it would do
raiz-cli uninstall 7-Zip --silent --yes    uninstall without asking
raiz-cli orphans                           leftovers from programs that are gone
raiz-cli clean                             temporary files
raiz-cli startup                           what starts with Windows
raiz-cli quarantine list                   what is kept just in case
raiz-cli history                           everything it removed
```

Most of them accept `--json`. With `--demo` it works on a simulated Windows and touches nothing. `raiz-cli <command> --help` explains each one.

## Check the download

Every version comes with a `SHA256SUMS.txt`. In PowerShell:

```powershell
Get-FileHash .\Raiz-instalador.exe
```

GitHub builds the files in the open, and with [GitHub CLI](https://cli.github.com) you can check which code they came from:

```bash
gh attestation verify Raiz-instalador.exe --repo Albeiro999/Desinstalador-prueba
```

## For developers

It is written in Rust with [egui](https://github.com/emilk/egui). With [rustup](https://rustup.rs) installed:

```bash
cargo run -p raiz-gui -- --demo
```

`--demo` uses a simulated Windows: it also runs on Linux and doesn't touch your PC.

| Folder | What is in it |
|---|---|
| `crates/raiz-core` | The engine: inventory, search, undo, clean-up and startup |
| `crates/raiz-gui` | The interface (`raiz.exe`) |
| `crates/raiz-cli` | The command line (`raiz-cli.exe`) |
| `installer` | The installer (Inno Setup) |
| `docs` | [How it works inside](docs/HOW-IT-WORKS.md) and the [1.0 design](docs/dev/diseno-1.0.md) (in Spanish) |

The code and its comments are in Spanish.

## Licence

[MIT](LICENSE). Those of the components it uses are in [LICENCIAS-DE-TERCEROS.txt](LICENCIAS-DE-TERCEROS.txt).
