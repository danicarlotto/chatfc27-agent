# ChatFC27 Windows agent: source code

This repository holds the source of every program and script inside `ChatFC27-Agente-Windows-x64.exe`, the installer published on Nexus Mods.

ChatFC27 is a companion for EA SPORTS FC 27 Manager Career. The web chat runs on https://chatfc27.com. This tray app reads the career save the player picks and keeps the chat in sync with it.

The chat server is not part of this repository.

## What is in the installer

| Installed file | Source | What it does |
| --- | --- | --- |
| `ChatFC27.exe` | `scripts/AgentLauncher.cs` | Runs `ChatFC27.ps1` inside its own process with the Windows PowerShell 5.1 engine. It starts no `powershell.exe` and does not bypass the execution policy: it uses `RemoteSigned` for its own process only. |
| `ChatFC27.ps1`, `BrowserLink.ps1`, `Sync.ps1`, `Diagnostics.ps1`, `LiveSync.ps1` | `agent/` | The tray app, setup wizard, career sync and error report. |
| `chatfc27-codec.exe` | `agent/src`, `agent/Cargo.toml`, `agent/Cargo.lock` | A Rust program that reads the career save. When the player allows it, it writes the changes agreed in the chat. |
| `live/*.lua` | `agent/live/` | Scripts for FC 27 Live Editor. They are used only if Live Editor is installed. |
| Installer | `scripts/agent-installer.nsi` | Built with NSIS 3. |

## Network use

The agent connects only to `https://chatfc27.com/api.php`, over HTTPS, and does not follow redirects. The chat needs the current state of the career, so the agent does not work offline.

| Action | When | Data sent |
| --- | --- | --- |
| `agent_link_exchange`, `agent_pair` | When the player links the PC to their account | The one-time code from the browser and a device hash |
| `sync` | When the game saves the career, and when the player clicks Sync career | The season summary: club, squad, results, ratings and inbox messages |
| `agent_pending`, `agent_result` | During a sync | Which pending chat changes were applied |
| `agent_diagnostic` | After an error | The stage, the error code, the app version and the time |

- **Device hash:** The agent sends SHA-256 of `ChatFC27/device/v1|<host>|windows|<MachineGuid>`. The raw MachineGuid never leaves the PC, and the hash lets each free account link one PC.
- **Never sent:** The save file, other files, the Windows user name and any personal data.
- **Linking:** The agent opens the player's browser and waits for the reply on a random port bound to `127.0.0.1` only.
- **Account token:** Stored in `%LOCALAPPDATA%\ChatFC27\settings.json`, encrypted with Windows DPAPI.
- **Updates:** The agent does not update itself and does not download anything. New versions are published on Nexus Mods.

## Player consent

The setup wizard asks two questions. Both are checked by default, and the player can change them later from the tray menu, under **Trocar carreira ou configurar…** (Change career or settings).

- **Apply conversation consequences to the save:** When unchecked, the agent only reads the save. When checked, the agent keeps a `.bak` copy of the save in the same folder before each write.
- **Install the Live Editor script:** When unchecked, the agent removes `lua/autorun/chatfc27-apply-overall.lua` from the Live Editor folder.

## Build

You need:

- Windows 10 or 11
- Rust (stable, MSVC target)
- The .NET Framework 4.x `csc.exe` that ships with Windows
- NSIS 3

To build the installer, run:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-agent.ps1 -NsisCompiler "C:\Program Files (x86)\NSIS\makensis.exe"
```

The script prints the installer path and its SHA-256. The build embeds timestamps, so its hash will not match the published file byte for byte.

The SHA-256 of the published installer is listed in the `README.txt` inside the Nexus Mods archive and on the mod page. To check a downloaded installer against it, run:

```powershell
Get-FileHash -Algorithm SHA256 .\ChatFC27-Agente-Windows-x64.exe
```

## License

All rights reserved. The source code is published so that people can review it. See [LICENSE](LICENSE).
