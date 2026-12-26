# How Raíz works

[Leer en español](COMO-FUNCIONA.md)

Raíz removes a program and whatever it scattered around your PC. To avoid taking anything it shouldn't, it follows one rule: **proof, not resemblance**. Everything it finds comes with the reason it believes it belongs to that program, and only what is proven gets ticked on its own.

*Raíz* is Spanish for *root*.

## What happens when you remove a program

1. **It takes notes.** Before touching anything, it writes down the program's folder, its `.exe` files, when it was installed and whether it starts with Windows. Once the program is gone there would be no way to know.
2. **It runs the program's own uninstaller**, which knows the program best. Raíz waits for it to really finish: it follows the helpers it launches, and doesn't hang waiting for a browser or a game launcher it leaves open.
3. **It looks for leftovers** in the places listed below.
4. **It shows them to you.** A summary with a few groups; open one and every path has its own “Why?”.
5. **It removes them and keeps them.** Everything moves to a folder of Raíz's, and one button puts it back.

If the uninstaller is missing or broken, **Remove without its uninstaller** does the same minus step two.

**Store apps** are removed by Windows, but it keeps a copy of the ones it came with, in case you create another account, and of any app that a deleted account had. If nobody else uses the app, Raíz deletes that copy. Accounts you create later won't have it: it can be installed for free from the Store. If another account on the computer uses the app, its files stay, and Raíz tells you so.

## Where it looks

| Place | What it finds |
|---|---|
| Program Files, AppData, ProgramData, Documents and `.something` folders | Folders of the program or its maker |
| Start menu and desktop | Shortcuts that open it, and the icons of games |
| Registry | Its settings, its entry in the list of programs, `App Paths` and what Windows Installer stored about it |
| File types and right-click menu | Associated extensions, menu items and COM components |
| Startup | Startup entries, services and scheduled tasks |
| Network | Firewall rules for its files |
| PATH variable | Its folders |
| Browsers | Connectors it installed for Chrome, Edge or Firefox |
| What Windows notes down elsewhere | Tray icons, camera and microphone permissions, graphics preferences, game bar, crash reports, Event Viewer sources, “Open with” and usage traces |

## What counts as proof

| On screen | When | Ticked on its own? |
|---|---|---|
| **Belongs to it** | It is in the program's folder, points to it, runs one of its files, Windows wrote it during setup, it has the program's name or its folder's, or it is where the program is known to keep its things | Yes |
| **Looks like it** | The name is short or common, only the first word matches, or it was created together with the program | No |
| **Not sure** | The name is similar and there is nothing else | No |

The same name isn't always enough. `Google\Chrome` doesn't belong to “Chrome Remote Desktop”, the Blender 3.6 folder isn't Blender 4.1's, and “Foo Beta”'s isn't “Foo”'s.

And some programs go by another name: Visual Studio Code keeps its settings in `Code`, and “Logitech G HUB” in `LGHUB`. Raíz works it out from the names of its folder and its executable and, for the best-known ones, from a list. A test installs over a hundred programs at once and checks that each one finds everything of its own and none shows anything of another.

## What it never touches

- **Windows**, its folders and its keys.
- **What another installed program uses.** It stays, and Raíz tells you which program needs it.
- **Shared folders**, such as audio plug-in folders, or a maker's folder with more programs inside.
- **Your folders.** Your user folder, Documents, Downloads, OneDrive and AppData are never removed. Inside them it only offers the program's own folder and, if that is in Documents, unticked.
- **What is yours.** Saved games, notes, projects, bookmarks, passwords, servers, mail, messages, wallets and documents get their own section, unticked. So does what you made with the program: OBS scenes, Stream Deck profiles, your brushes. Raíz knows over a hundred and fifty places where programs keep things like these. If you choose to remove them, they are kept until you delete them yourself, unless you have turned on “Delete permanently” in **Settings**. If there is a large cache next to them, the kind a program makes again by itself, that one is ticked, separately.
- **What it can't read.** A denied permission, a missing drive or an odd path mean “unknown”, and the unknown is never offered.

The rules are checked while searching and again right before removing.

## How undo works

Whatever is removed goes to `C:\ProgramData\Raiz\quarantine\<code>`:

```text
manifest.json   what was removed, from where, and its state
files\          files and folders
reg\            registry keys and services
tasks\          scheduled tasks
```

Only Windows and the PC's administrators can open that folder.

- Every step is written down **before** it is taken. If the power goes out halfway, what is missing can still be put back.
- Putting things back never overwrites anything newer. If you reinstalled the program and it has new settings, those stay, and the old ones remain kept.
- After 7 days, or as many as you choose, Raíz tells you and deletes it the next time you open it, with a day's grace. What another account on the PC kept waits until Raíz is opened from that account.
- Space is freed when what was kept is deleted. Until then Raíz counts it separately.

The restore point is another safety net, and it belongs to Windows: it takes the whole system back to how it was. Windows makes one a day at most, and sometimes says it made one when it didn't: Raíz checks, and tells you.

Two things can't be undone: temporary files from **Clean-up**, and anything you remove with permanent deletion turned on in **Settings**. Both warn you first.

## The other pages

**Leftovers from programs that are gone.** Shortcuts, startup entries, tasks, services and entries in the list of programs that point to something that no longer exists. Also folders of programs Windows remembers opening and that are gone; those are never ticked on their own.

**Temporary files.** A closed list of places. In temporary folders, only what hasn't changed in 7 days, isn't in use and isn't named by anything that still has to run. If a document turns up, it is set apart and left unticked.

**Startup.** It uses the same switches as Windows: what you turn off here also shows as off in Task Manager (or in Task Scheduler, if it is a task), and you can turn it back on. A program that is already open stays open until you close it. Services are only shown.

**Size.** Raíz measures the program's folder. If it doesn't know where that is, it uses what its installer declared.

**Last used.** It comes from what Windows notes when you open a program. If Windows doesn't know, Raíz says “No data” and doesn't count it as forgotten.

## Permissions

Raíz asks for administrator rights because many programs are installed for the whole PC. In return, it guards against being tricked by another program: before moving or deleting, it checks that a folder is what it claims to be and holds it so nobody can swap it, and it doesn't trust links that weren't created by an administrator. Uninstallers that belong to a single user run with that user's rights.

It goes online for one thing only: asking GitHub whether there is a new version, once a day. It sends nothing about your PC, and you can turn it off in **Settings**.

## What Raíz leaves on your PC

| Where | What |
|---|---|
| `%APPDATA%\Raiz` | Your settings |
| `%LOCALAPPDATA%\Raiz` | The log file, to find out what happened if something fails |
| `C:\ProgramData\Raiz` | What is kept just in case, and the history |

Its uninstaller takes it all away. If something is still kept just in case, it asks first.

## What it doesn't do

On its own it doesn't remove drivers or Windows components, it doesn't “clean the registry” in general, and it doesn't promise to speed up your PC. Those things break more than they fix. If a driver comes with its own uninstaller, like NVIDIA's, it is in the list and it's up to you.

It also has no say in what each program's own uninstaller does. Some, like Notepad++'s, delete the settings and your notes too when told not to ask. Raíz puts a net under that: before opening it silently it saves what is yours, without copying it or taking up more space, and if the uninstaller deletes it, Raíz puts it back where it was. If it can't save it, it doesn't open it. With its own windows it is different: there it asks you, and your answer is what counts.

And it warns you. If the program's folder has saved games, notes or documents of yours, or a Store app keeps them (Windows deletes its data along with it), Raíz tells you first and opens the folder so you can copy them. When you remove several at once, it leaves that one for you to do separately.

## How it is tested

The engine works against a description of Windows (registry, files and services) that is swapped for a simulated Windows in tests. That covers the hard cases: programs sharing a folder, power cuts at every step, full disks, or files held open by another program.

On top of that, with every change GitHub opens Raíz on a real Windows, installs well-known programs, removes them, and checks what is left and that whatever is put back is identical. The full rules are in the [1.0 design document](dev/diseno-1.0.md) (in Spanish).
