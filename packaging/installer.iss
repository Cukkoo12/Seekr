; Inno Setup: ISCC /DAppVersion=0.1.0 packaging\installer.iss  →  dist\Bulucu-Setup-<sürüm>.exe
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{B7C1A0E2-5D3F-4B6A-9C11-5E8F2A7D4C10}
AppName=Bulucu
AppVersion={#AppVersion}
AppPublisher=Musa Turhan
DefaultDirName={autopf}\Bulucu
DefaultGroupName=Bulucu
OutputDir=..\dist
OutputBaseFilename=Bulucu-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\Bulucu.exe
LicenseFile=..\LICENSE

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\dist\Bulucu\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{group}\Bulucu"; Filename: "{app}\Bulucu.exe"
Name: "{autodesktop}\Bulucu"; Filename: "{app}\Bulucu.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Run]
Filename: "{app}\Bulucu.exe"; Description: "{cm:LaunchProgram,Bulucu}"; Flags: nowait postinstall skipifsilent
