#define MyAppName "LiteDroid"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "LiteDroid Contributors"
#define MyAppURL "https://github.com/litedroid/litedroid"
#define MyAppExeName "LiteDroidManager.exe"

[Setup]
AppId={{7B6F5C4D-91B2-4F8E-B8F1-5A1A0E913401}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
OutputDir=..\dist-installer
OutputBaseFilename=LiteDroid_Setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName} Android Emulator

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\LiteDroidManager.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\LiteDroidPlayer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\config\packages.json"; DestDir: "{app}\config"; Flags: ignoreversion
Source: "..\assets\wallpapers\pixel_2_xl.jpg"; DestDir: "{app}\assets\wallpapers"; Flags: ignoreversion
Source: "..\assets\wallpapers\pixel_8.jpg"; DestDir: "{app}\assets\wallpapers"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
var
  KeepUserData: Boolean;

function InitializeUninstall(): Boolean;
var
  Answer: Integer;
begin
  Answer := MsgBox(
    'Bạn có muốn xóa toàn bộ máy ảo Android, SDK và dữ liệu game trong %LOCALAPPDATA%\LiteDroid không?' #13#10 +
    'Chọn YES để xóa sạch hoàn toàn, chọn NO để giữ lại dữ liệu game/máy ảo.',
    mbConfirmation, MB_YESNOCANCEL);
  if Answer = IDCANCEL then
  begin
    Result := False;
    exit;
  end;
  KeepUserData := (Answer = IDNO);
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if (CurUninstallStep = usPostUninstall) and (not KeepUserData) then
  begin
    DataDir := ExpandConstant('{localappdata}\LiteDroid');
    if DirExists(DataDir) then
      DelTree(DataDir, True, True, True);
  end;
end;
