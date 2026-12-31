# Transom

A light operating system for old and new PCs that runs Windows programs and
games. It is built first for gaming performance and second as a stable home
server.

- Linux kernel, with Wine/Proton running Windows apps and games.
- Our own init, desktop and permission system, all configured from one readable
  INI file.
- A read-only, signed system image with automatic rollback.
- Every system change needs the user's password at a secure prompt.
- Apps are contained: Windows apps in their own bottles, Linux apps in Flatpak.

Status: roadmap steps 1 to 14 and 16 done, step 15 (real hardware) under
way on four PCs, step 18 (manual and release) started; installed systems
take signed updates (the eighth is in progress). See the roadmap.

- [User manual](docs/index.html), from the chapters in [docs/manual](docs/manual/README.md)

The project's own notes, on how things are built and why:

- [Design](docs/design.md)
- [Roadmap](docs/roadmap.md)
- [The desktop](docs/desktop.md): taskbar, start menu, windows, File
  Explorer, Terminal, Notepad, Task Manager, drive letters
- [Accounts, sign-in and authorisation](docs/accounts.md)
- [system.ini and the transom command](docs/system-ini.md)
- [Network and remote access](docs/network.md)
- [Graphics and the compositor](docs/graphics.md)
- [Windows programs (bottles)](docs/bottles.md)
- [Quill, the scripting language](docs/quill.md) and
  [Quill Server Pages](docs/qsp.md)
- [Jalousie, the web browser](docs/browser.md),
  [server roles](docs/roles.md), [updates](docs/updates.md),
  [hardware](docs/hardware.md)
- [Recipes and the build system](docs/recipes.md), [testing](docs/testing.md)

**How it is made.** Transom is made by a small team at Command Line
Automation, an Australian company, with Claude, Anthropic's AI model, as a
coding assistant. Every change is built, tested in virtual machines
([testing](docs/testing.md); the tests are in `tests/`) and tried on real PCs
before it ships.

Transom™ and Jalousie™ are trade marks of Command Line Automation Pty Ltd:
the code is free under the GPL, and [TRADEMARKS.md](TRADEMARKS.md) says how the
names may be used (forks are welcome under names of their own). Windows is a
trademark of Microsoft; Transom is not affiliated with or endorsed by
Microsoft.

Licence: GPL-3.0-or-later (see [LICENSE](LICENSE)). Bundled components keep
their own licences. The desktop programs and the compositor use Slint under
its GPL-3.0-only licence, so those programs as a whole are GPL-3.0-only.
