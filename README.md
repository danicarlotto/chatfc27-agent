# ChatFC27 Client v3.0.1 — Open-Source Companion for EA SPORTS FC 27

This repository holds the complete MIT-licensed source code of the ChatFC27 client tools for **EA SPORTS FC 27 Manager Career**:

1. **Zero-EXE Live Editor Bridge (`agent/live/chatfc27.lua`)** — plain-text Lua script for FC 27 Live Editor. Zero executables, zero network calls from the game. Exports your career summary to `%USERPROFILE%\Documents\ChatFC27\career-state.json` and applies agreed OVR/morale updates from `pending-actions.json`. Synced directly by your Chrome/Edge browser at `https://chatfc27.com/webapp`.
2. **Portable Windows Companion (`ChatFC27.exe`, pure Rust)** — single native executable for players who do not use Live Editor or prefer background save-file sync.

## Security & Architecture Highlights (v3.0.1)

- **Zero PowerShell, zero .NET Runspace host, zero NSIS installer:** rewritten completely in pure Rust (`agent/src/`).
- **Zero keyboard hooks or input simulation:** no `SendInput`, no `GetAsyncKeyState`, no `Add-Type`.
- **Zero listening sockets and zero Registry writes:** uses TV-style device code pairing (`ABCD-2345`) over outbound HTTPS (`WinHTTP` native Windows TLS) with no local TCP listener and no `HKCU\Software\Classes` protocol registration.
- **No `MachineGuid` registry reads:** uses a local random installation secret encrypted with Windows DPAPI (`CryptProtectData`) inside `%LOCALAPPDATA%\ChatFC27\settings-v3.json`.
- **No copyrighted game catalogs:** EA player catalogs and game text templates live on the web server (`chatfc27.com`), never inside this repository or client binary.
- **No self-updater and no background downloads:** new releases are built reproducibly on GitHub Actions with verifiable provenance attestations.

## Verify Build Provenance

Every release artifact built by GitHub Actions carries an official GitHub Build Provenance Attestation. Anyone (including Nexus Mods moderators) can cryptographically verify that a downloaded `.exe` or `.zip` was built unmodified from this repository:

```bash
gh attestation verify ChatFC27.exe --repo danicarlotto/chatfc27-agent
gh attestation verify ChatFC27-Windows-x64-Portable.zip --repo danicarlotto/chatfc27-agent
```

## Build Locally (Windows 10 / 11)

Requirements: Rust stable (`x86_64-pc-windows-msvc`) and Windows 10/11 SDK (`rc.exe`).

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-agent.ps1
powershell -ExecutionPolicy Bypass -File scripts/build-nexus-lua.ps1
```

## License

MIT License — see [LICENSE](LICENSE).
