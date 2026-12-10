; Per-user installer. No administrator account is required.
; The firewall rule is a separate button inside the app (it asks for elevation).

#define MyAppName "NearDrop"
#define MyAppVersion "0.1.0"
#define MyAppExe "neardrop.exe"

[Setup]
AppId={{A7B1E5C2-4D18-4B7A-9C31-0E5F2A6B8D10}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=NearDrop
DefaultDirName={localappdata}\NearDrop
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
OutputDir=output
OutputBaseFilename=NearDrop-Setup
SetupIconFile=..\assets\neardrop.ico
UninstallDisplayIcon={app}\{#MyAppExe}
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
PrivilegesRequired=lowest
WizardStyle=modern

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Desktop shortcut"; GroupDescription: "Shortcuts"; Flags: unchecked

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\{#MyAppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\shortcuts\*"; DestDir: "{app}\shortcuts"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\NearDrop"; Filename: "{app}\{#MyAppExe}"
Name: "{autodesktop}\NearDrop"; Filename: "{app}\{#MyAppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExe}"; Parameters: "--register"; Flags: runhidden waituntilterminated
Filename: "{app}\{#MyAppExe}"; Description: "Launch NearDrop"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExe}"; Parameters: "--unregister"; Flags: runhidden waituntilterminated; RunOnceId: "UnregisterNearDrop"
