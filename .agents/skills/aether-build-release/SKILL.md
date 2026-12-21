---
name: aether-build-release
description: >-
  Build, test, package, tag, and publish a versioned Windows release of Aether Browser
  (v0.4.x / v0.5.0) while preserving older releases, updating WORKLOG.md, and pushing
  detailed commits to GitHub.
---

# Samarium Browser — Build & Release Skill

Use this skill whenever preparing a new update or versioned release of Samarium Browser.

## 1. Bump Semantic Version
Update the version string (e.g., `1.1.0`) in:
1. `Cargo.toml` (`[workspace.package] version = "X.Y.Z"`) — `browser-ai` `/health` and MCP `initialize` automatically pick this up via `env!("CARGO_PKG_VERSION")`.
2. `installer/samarium.iss` (`AppVersion=X.Y.Z`, `OutputBaseFilename=Samarium-Setup-X.Y.Z`).
3. `installer/Install-Samarium.ps1` (`$AppVersion = "X.Y.Z"` and `Samarium-X.Y.Z-win64\samarium.exe`).
4. `README.md` (top release badge).

## 2. Test & Compile Release (PowerShell 5.1)
Remember: `.cargo/config.toml` builds to `C:/Users/Farid/AppData/Local/aether-target` (~50–90s release build).
```powershell
Stop-Process -Name samarium -Force -ErrorAction SilentlyContinue
cargo test --workspace
if ($LASTEXITCODE -eq 0) { cargo build --release -p browser-app }
```
Verify **all unit tests pass** and **0 compiler warnings**.

## 3. Package & Verify Live Binary
Never delete older `dist\Aether-*-win64` or `dist\Samarium-*-win64` directories or zips.
```powershell
$ver = "X.Y.Z"
$exe = "C:\Users\Farid\AppData\Local\aether-target\release\samarium.exe"
$distDir = "G:\My Drive\Browser\dist\Samarium-$ver-win64"
$zipPath = "G:\My Drive\Browser\dist\Samarium-$ver-win64.zip"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
Copy-Item $exe "$distDir\samarium.exe" -Force
Copy-Item "G:\My Drive\Browser\assets\samarium.ico" "$distDir\samarium.ico" -Force
Copy-Item "G:\My Drive\Browser\installer\Install-Samarium.ps1" "$distDir\Install-Samarium.ps1" -Force
Copy-Item "G:\My Drive\Browser\installer\Uninstall-Samarium.ps1" "$distDir\Uninstall-Samarium.ps1" -Force
Copy-Item "G:\My Drive\Browser\README.md" "$distDir\README.md" -Force
if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
Compress-Archive -Path "$distDir\*" -DestinationPath $zipPath -CompressionLevel Optimal
if (Test-Path "$env:LOCALAPPDATA\Samarium") { Copy-Item $exe "$env:LOCALAPPDATA\Samarium\samarium.exe" -Force }
Start-Process -FilePath $exe
Start-Sleep -Seconds 3
Invoke-RestMethod -Uri "http://127.0.0.1:47777/health" -TimeoutSec 5
```

## 4. Update `WORKLOG.md`, Commit & Tag (Local Only)
1. Append a concise technical engineering entry (What, Where, Why, Verification) to `WORKLOG.md` — **never include chat transcripts**.
2. Write a **detailed multi-line commit message** to a scratch file and commit locally via `git commit -F <file>`.
3. Create an annotated tag locally if releasing: `git tag -a vX.Y.Z -m "..."`.

## 5. Push to GitHub & Publish Release (**Explicit Approval Only**)
> **CRITICAL RULE:** **NEVER** run `git push`, push tags, or publish a GitHub Release automatically. **Only push to GitHub at the exact moment the user explicitly says "push".**

When (and only when) the user explicitly says **"push"**:
1. Run `git push origin main --tags` (or `git push origin main` if no new tag). If `git` is not in `PATH`, use `C:\Users\Farid\AppData\Local\MinGit\cmd\git.exe`.
2. If publishing a versioned release (or performing GitHub web actions like renaming the repo or creating a Release), stage `Samarium-X.Y.Z-win64.zip` into `<ArtifactDir>/browser_sandbox/uploads/Samarium-X.Y.Z-win64.zip` and use the **built-in browser subagent** to publish a new GitHub Release at `https://github.com/FaridBairamli/samarium-browser/releases/new?tag=vX.Y.Z` (leaving all older releases intact).
