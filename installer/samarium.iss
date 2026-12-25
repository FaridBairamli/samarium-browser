; Samarium Browser — Professional Inno Setup Windows Installer Script
; Compile with Inno Setup 6:
;   "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer\samarium.iss

[Setup]
AppId={{B8F5C321-0A64-5D2C-9E72-SAMARIUM0101}
AppName=Samarium Browser
AppVersion=2.1.0
AppVerName=Samarium Browser 2.1.0
AppPublisher=Samarium Contributors
AppPublisherURL=https://github.com/FaridBairamli/samarium-browser
AppSupportURL=https://github.com/FaridBairamli/samarium-browser/issues
AppUpdatesURL=https://github.com/FaridBairamli/samarium-browser/releases
DefaultDirName={localappdata}\Samarium
DefaultGroupName=Samarium Browser
AllowNoIcons=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\samarium.ico
UninstallDisplayIcon={app}\samarium.exe
UninstallDisplayName=Samarium Browser
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=Samarium-Setup-2.1.0
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
VersionInfoVersion=2.1.0.0
VersionInfoCompany=Samarium Contributors
VersionInfoDescription=Samarium Browser Setup
VersionInfoProductName=Samarium Browser
VersionInfoProductVersion=2.1.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "registerbrowser"; Description: "Register Samarium Browser in Windows Default Apps (HTTP/HTTPS/HTML)"; GroupDescription: "System Integration:"

[Files]
Source: "C:\Users\Farid\AppData\Local\aether-target\release\samarium.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\samarium.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Samarium Browser"; Filename: "{app}\samarium.exe"; IconFilename: "{app}\samarium.ico"
Name: "{group}\Uninstall Samarium Browser"; Filename: "{uninstallexe}"; IconFilename: "{app}\samarium.ico"
Name: "{autodesktop}\Samarium Browser"; Filename: "{app}\samarium.exe"; IconFilename: "{app}\samarium.ico"; Tasks: desktopicon

[Registry]
; Register Samarium Browser for per-user Windows Default Apps (no admin required)
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser"; ValueType: string; ValueName: ""; ValueData: "Samarium Browser"; Flags: uninsdeletekey; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Samarium Browser"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Pure-Rust & WebView2 dual-engine desktop web browser with built-in MCP server"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\samarium.ico,0"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "SamariumHTML"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "SamariumHTML"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "SamariumHTML"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "SamariumHTML"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\samarium.ico,0"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\SamariumBrowser\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\samarium.exe"" ""%1"""; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Samarium Browser"; ValueData: "Software\Clients\StartMenuInternet\SamariumBrowser\Capabilities"; Flags: uninsdeletevalue; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Classes\SamariumHTML"; ValueType: string; ValueName: ""; ValueData: "Samarium HTML Document"; Flags: uninsdeletekey; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Classes\SamariumHTML\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\samarium.ico,0"; Tasks: registerbrowser
Root: HKCU; Subkey: "Software\Classes\SamariumHTML\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\samarium.exe"" ""%1"""; Tasks: registerbrowser

[Run]
Filename: "{app}\samarium.exe"; Description: "{cm:LaunchProgram,Samarium Browser}"; Flags: nowait postinstall skipifsilent
