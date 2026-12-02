; Optional per-user installer for xrs.
;
; Inno Setup 6 is not required to distribute xrs: scripts\package.cmd plus
; scripts\install.ps1 install the same files with nothing but PowerShell. Use this
; script when a real installer with an uninstaller entry is wanted:
;
;   scripts\package.cmd
;   iscc packaging\xrs.iss
;
; It installs into %LOCALAPPDATA%\Programs\xrs (no administrator rights), and
; OutputDir points at dist so the installer lands next to the zip.

; Keep AppVersion in step with the version in Cargo.toml.
#define AppName "xrs"
#define AppVersion "1.0.0"
#define AppPublisher "xrs contributors"
#define AppExeName "xrs.exe"
#define AppId "{{B0E9A8F4-1F9C-4D3E-9C0B-6E1D2F7A5C11}"

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\xrs
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Per-user install: nothing needs elevation, so no UAC prompt and no HKLM keys.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64
ArchitecturesInstallIn64BitMode=x64
OutputDir=..\dist
OutputBaseFilename=xrs-{#AppVersion}-setup-windows-x64
SetupIconFile=..\assets\app\icon.ico
UninstallDisplayIcon={app}\{#AppExeName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Files]
; Build the package first (scripts\package.cmd): dist\xrs holds the executables,
; the licence, the readme and libmpv-2.dll when it is available.
Source: "..\dist\xrs\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; The per-user data directory (settings, session, logs) is left alone on purpose.
Type: dirifempty; Name: "{app}"
