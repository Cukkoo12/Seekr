; Inno Setup: ISCC /DAppVersion=0.6.0 packaging\installer.iss  →  dist\Seekr-Setup-<version>.exe
#ifndef AppVersion
  #define AppVersion "0.6.0"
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
SetupIconFile=..\assets\seekr.ico
WizardStyle=modern
WizardImageFile=..\assets\wizard.bmp
WizardSmallImageFile=..\assets\wizard-small.bmp
LicenseFile=..\LICENSE

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\target\release\Seekr.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\onnxruntime.dll"; DestDir: "{app}"; Flags: ignoreversion
; Semantic-search model, downloaded during setup (see [Code]); skipped if the download did not happen
Source: "{tmp}\model.onnx"; DestDir: "{localappdata}\Seekr\models\e5-small-lite"; Flags: external ignoreversion; Tasks: downloadmodel; Check: ModelDownloaded
Source: "{tmp}\tokenizer.json"; DestDir: "{localappdata}\Seekr\models\e5-small-lite"; Flags: external ignoreversion; Tasks: downloadmodel; Check: ModelDownloaded

[Icons]
Name: "{group}\Seekr"; Filename: "{app}\Seekr.exe"
Name: "{autodesktop}\Seekr"; Filename: "{app}\Seekr.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"
Name: "downloadmodel"; Description: "{cm:DownloadModel}"; GroupDescription: "{cm:SemanticSearch}"

[CustomMessages]
english.DownloadModel=Download the semantic search model now (~60 MB, needs internet)
english.SemanticSearch=Semantic search:
turkish.DownloadModel=Anlamsal arama modelini şimdi indir (~60 MB, internet gerekir)
turkish.SemanticSearch=Anlamsal arama:

[UninstallDelete]
; Only the downloaded model is removed on uninstall; index.db, settings.json and seekr.log are kept.
Type: filesandordirs; Name: "{localappdata}\Seekr\models"

[Run]
Filename: "{app}\Seekr.exe"; Description: "{cm:LaunchProgram,Seekr}"; Flags: nowait postinstall skipifsilent

[Code]
// Keep these in sync with src/embed.rs (a test checks it).
const
  ModelBaseUrlHf = 'https://huggingface.co/Cukkoo12/seekr-e5-small-lite/resolve/main';
  ModelBaseUrlGh = 'https://github.com/Cukkoo12/seekr/releases/download/model-e5-small-lite-1';
  ModelSha256 = 'b4250c8ef123a2ac0dd95c643eca5b98181ea2bf992d8c3e7bb7c787be4a67ab';
  TokenizerSha256 = 'd828d239de2365de03a558bef98a936d64b4d3bec85b7e11fb50a9b511256f16';

var
  DownloadPage: TDownloadWizardPage;
  ModelOk: Boolean;

function ModelDownloaded: Boolean;
begin
  Result := ModelOk;
end;

function OnDownloadProgress(const Url, FileName: String; const Progress, ProgressMax: Int64): Boolean;
begin
  Result := True;
end;

procedure InitializeWizard;
begin
  DownloadPage := CreateDownloadPage(SetupMessage(msgWizardPreparing), SetupMessage(msgPreparingDesc),
    @OnDownloadProgress);
end;

// Try one download source; returns True if both files arrived and their checksums matched.
function TryDownload(const BaseUrl: String): Boolean;
begin
  Result := False;
  DownloadPage.Clear;
  DownloadPage.Add(BaseUrl + '/model.onnx', 'model.onnx', ModelSha256);
  DownloadPage.Add(BaseUrl + '/tokenizer.json', 'tokenizer.json', TokenizerSha256);
  DownloadPage.Show;
  try
    try
      DownloadPage.Download;
      Result := True;
    except
      if not DownloadPage.AbortedByUser then
        Log('Model download from ' + BaseUrl + ' failed: ' + GetExceptionMessage);
    end;
  finally
    DownloadPage.Hide;
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpReady) and WizardIsTaskSelected('downloadmodel') then
  begin
    // Hugging Face first (fast for most connections), the GitHub release as a backup.
    // If both fail the installation still finishes; the app has a "Download model" button.
    ModelOk := TryDownload(ModelBaseUrlHf);
    if (not ModelOk) and (not DownloadPage.AbortedByUser) then
      ModelOk := TryDownload(ModelBaseUrlGh);
  end;
end;
