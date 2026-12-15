; Inno Setup: ISCC /DAppVersion=0.1.3 packaging\installer.iss  →  dist\Seekr-Setup-<version>.exe
#ifndef AppVersion
  #define AppVersion "0.1.3"
#endif

[Setup]
AppId={{B7C1A0E2-5D3F-4B6A-9C11-5E8F2A7D4C10}
AppName=Seekr
AppVersion={#AppVersion}
AppPublisher=Musa Turhan
DefaultDirName={autopf}\Seekr
DefaultGroupName=Seekr
OutputDir=..\dist
OutputBaseFilename=Seekr-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\Seekr.exe
LicenseFile=..\LICENSE

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\dist\Seekr\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{group}\Seekr"; Filename: "{app}\Seekr.exe"
Name: "{autodesktop}\Seekr"; Filename: "{app}\Seekr.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Run]
Filename: "{app}\Seekr.exe"; Description: "{cm:LaunchProgram,Seekr}"; Flags: nowait postinstall skipifsilent
