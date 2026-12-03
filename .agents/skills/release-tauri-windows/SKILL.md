---
name: release-tauri-windows
description: >-
  Builds, tests, browser-verifies, packages (NSIS), silently installs, and pushes
  Windows releases for Central LLM Interface App, including Cargo PATH setup,
  Windows 11 Explorer icon-cache rebuilds when branding changes, and detached GUI relaunch.
  Use when shipping a new app version or refreshing taskbar/desktop icons on Windows.
---

# Release Central LLM Interface App (Windows + NSIS)

## Steps

1. **Sync Version Across Manifests**
   Update `"version"` / `version` identically in:
   - `package.json`
   - `src-tauri/tauri.conf.json`
   - `src-tauri/Cargo.toml`

2. **Prepare Rust/Cargo Environment**
   Prepend Cargo to `PATH` in every PowerShell session before running Rust or Tauri commands:
   ```powershell
   $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
   ```

3. **Run Full Automated Tests & Frontend Build**
   ```powershell
   npm test
   npm run build
   cargo test --workspace
   ```
   Do not bundle until all Vitest suites, TypeScript/Vite build, and Cargo workspace tests pass.

4. **Verify UI Changes in Live Browser**
   Start `npm run dev -- --port 5173` as a daemon, visually and interactively verify the changed UI flows in a browser (checking console errors and responsive layout), then kill the dev server daemon before bundling.

5. **Build NSIS Installer & Stage Copy**
   ```powershell
   $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
   npm run tauri build -- --bundles nsis
   ```
   Copy `target\release\bundle\nsis\Central LLM Interface App_<ver>_x64-setup.exe` to:
   `C:\Users\borna\Downloads\Central LLM-installer\Central LLM Interface App_<ver>_x64-setup.exe`

6. **Silent Install & Integrity Verification**
   - Close any running `central-llm-interface.exe`.
   - Run the copied setup `.exe` with `/S` (`-Wait -PassThru`) and confirm `ExitCode == 0`.
   - Confirm `DisplayVersion` matches `<ver>` under `HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall`.
   - Confirm `PRAGMA integrity_check` returns `ok` on `C:\Users\borna\AppData\Roaming\app.central-llm-interface\studio.db`.

7. **Refresh Windows 11 Explorer Icon Cache (Only When Icons Changed)**
   If `src-tauri/icons/*` changed and the Windows taskbar still displays an old cached icon:
   - Stop `explorer.exe` (`taskkill /f /im explorer.exe`).
   - Delete `%LocalAppData%\IconCache.db` (if present) and `%LocalAppData%\Microsoft\Windows\Explorer\iconcache*.db` (never delete `thumbcache*.db`).
   - Start `explorer.exe` via an Interactive Scheduled Task (`Register-ScheduledTask`), then run `ie4uinit.exe -show` and `SHChangeNotify(0x08000000, 0, None, None)`.
   - Verify `explorer.exe` remains alive in `SessionId > 0` in a separate command.

8. **Relaunch App Detached & Push Release**
   - Launch `C:\Users\borna\AppData\Local\Central LLM Interface App\central-llm-interface.exe` via `Register-ScheduledTask` (`New-ScheduledTaskPrincipal -LogonType Interactive`), unregister the temporary task, and confirm the process persists in a **separate** `Get-Process` check.
   - Commit changes cleanly and push to `origin/main`.
