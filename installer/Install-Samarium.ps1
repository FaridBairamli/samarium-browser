# Samarium Browser — Native Windows Installer (No Admin Required)
# Installs Samarium to %LOCALAPPDATA%\Samarium, creates Start Menu & Desktop shortcuts,
# and registers an uninstaller in Windows Apps & Features.

param(
    [string]$SourceExe = ""
)

$ErrorActionPreference = "Stop"
$AppName = "Samarium Browser"
$AppVersion = "2.1.1"
$InstallDir = Join-Path $env:LOCALAPPDATA "Samarium"

if ([string]::IsNullOrWhiteSpace($SourceExe)) {
    $candidates = @(
        (Join-Path $PSScriptRoot "samarium.exe"),
        "C:\Users\Farid\AppData\Local\aether-target\release\samarium.exe",
        (Join-Path $PSScriptRoot "..\dist\Samarium-2.1.1-win64\samarium.exe")
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { $SourceExe = $c; break }
    }
}

if (-not (Test-Path $SourceExe)) {
    Write-Error "Could not locate samarium.exe. Build it first with: cargo build --release -p browser-app"
    exit 1
}

Write-Host "Installing $AppName v$AppVersion to $InstallDir ..." -ForegroundColor Cyan
Stop-Process -Name samarium -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Path $SourceExe -Destination (Join-Path $InstallDir "samarium.exe") -Force
Copy-Item -Path (Join-Path $PSScriptRoot "Uninstall-Samarium.ps1") -Destination (Join-Path $InstallDir "Uninstall-Samarium.ps1") -Force
$icoSrc = @(
    (Join-Path $PSScriptRoot "samarium.ico"),
    (Join-Path $PSScriptRoot "..\assets\samarium.ico")
) | Where-Object { Test-Path $_ } | Select-Object -First 1
$IcoPath = Join-Path $InstallDir "samarium.ico"
if ($icoSrc) { Copy-Item -Path $icoSrc -Destination $IcoPath -Force }

$TargetExe = Join-Path $InstallDir "samarium.exe"
$IconLoc = if (Test-Path $IcoPath) { "$IcoPath,0" } else { "$TargetExe,0" }
$WshShell = New-Object -ComObject WScript.Shell

# Desktop Shortcut
$DesktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "Samarium Browser.lnk"
$sc = $WshShell.CreateShortcut($DesktopLink)
$sc.TargetPath = $TargetExe
$sc.WorkingDirectory = $InstallDir
$sc.IconLocation = $IconLoc
$sc.Description = "Samarium Pure-Rust Desktop Browser"
$sc.Save()

# Start Menu Shortcuts (top-level for instant Windows Search + folder)
$StartRoot = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$scTop = $WshShell.CreateShortcut((Join-Path $StartRoot "Samarium Browser.lnk"))
$scTop.TargetPath = $TargetExe
$scTop.WorkingDirectory = $InstallDir
$scTop.IconLocation = $IconLoc
$scTop.Description = "Samarium Pure-Rust Desktop Browser"
$scTop.Save()

$StartDir = Join-Path $StartRoot "Samarium Browser"
New-Item -ItemType Directory -Force -Path $StartDir | Out-Null
$StartLink = Join-Path $StartDir "Samarium Browser.lnk"
$sc2 = $WshShell.CreateShortcut($StartLink)
$sc2.TargetPath = $TargetExe
$sc2.WorkingDirectory = $InstallDir
$sc2.IconLocation = $IconLoc
$sc2.Description = "Samarium Pure-Rust Desktop Browser"
$sc2.Save()

# Register in Windows Add/Remove Programs (Current User)
$RegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SamariumBrowser"
New-Item -Path $RegPath -Force | Out-Null
Set-ItemProperty -Path $RegPath -Name "DisplayName" -Value $AppName
Set-ItemProperty -Path $RegPath -Name "DisplayVersion" -Value $AppVersion
Set-ItemProperty -Path $RegPath -Name "Publisher" -Value "Samarium Contributors"
Set-ItemProperty -Path $RegPath -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $RegPath -Name "DisplayIcon" -Value $TargetExe
Set-ItemProperty -Path $RegPath -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\Uninstall-Samarium.ps1`""
Set-ItemProperty -Path $RegPath -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $RegPath -Name "NoRepair" -Value 1 -Type DWord

Write-Host "Installed $AppName successfully! Launch it from your Desktop or Start Menu." -ForegroundColor Green
