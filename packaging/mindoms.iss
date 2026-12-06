; Mindoms installer (Inno Setup). Built by CI; see .github/workflows/ci.yml, job "package".
; Per-user install, no administrator rights needed. Settings live in %APPDATA%\Mindoms and
; are never touched by install, upgrade or uninstall (plan section 18).
;
; Defines passed by CI: AppVersion, BinDir, FontDir, RepoDir, OutDir.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6F1D2B9E-3C47-4E8A-9B1F-5D2A7C0E4B83}
AppName=Mindoms
AppVersion={#AppVersion}
AppPublisher=Mindoms contributors
AppPublisherURL=https://github.com/Beicxxxx/mindoms-desktop
DefaultDirName={autopf}\Mindoms
DefaultGroupName=Mindoms
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
LicenseFile={#RepoDir}\LICENSE
OutputDir={#OutDir}
OutputBaseFilename=Mindoms-{#AppVersion}-x64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\mindoms-shell.exe
; The shell is stopped through its own --quit below, so the taskbar comes back cleanly.
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#BinDir}\mindoms-shell.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\mindoms-menubar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\mindoms-dock.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\mindoms-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#FontDir}\*"; DestDir: "{app}\fonts"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#RepoDir}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#RepoDir}\ASSETS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoDir}\README.zh-CN.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Mindoms"; Filename: "{app}\mindoms-shell.exe"

[Run]
Filename: "{app}\mindoms-shell.exe"; Description: "Start Mindoms"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\mindoms-shell.exe"; Parameters: "--quit"; Flags: runhidden waituntilterminated; RunOnceId: "QuitMindoms"

[Code]
// Stop a running Mindoms before files are replaced, so the taskbar is restored by the shell
// itself rather than by a killed process.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Exe: String;
begin
  Result := '';
  Exe := ExpandConstant('{app}\mindoms-shell.exe');
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;
