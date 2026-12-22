#ifndef MyAppVersion
  #define MyAppVersion "1.2.1"
#endif
#ifndef MyExePath
  #define MyExePath "..\..\target\release\ferrumterm.exe"
#endif

[Setup]
AppId={{8E9B7F42-5C3A-4E1D-9A7B-2F6C4D8E1A90}
AppName=FerrumTerm
AppVersion={#MyAppVersion}
AppVerName=FerrumTerm v{#MyAppVersion}
AppPublisher=FerrumTerm
AppComments=FerrumTerm GPU-accelerated Terminal Emulator
DefaultDirName={autopf}\FerrumTerm
DefaultGroupName=FerrumTerm
AllowNoIcons=yes
DisableProgramGroupPage=auto
LicenseFile=LICENSE-INSTALLER.txt
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=FerrumTerm-{#MyAppVersion}-Setup
SetupIconFile=..\..\alacritty\windows\ferrumterm.ico
UninstallDisplayIcon={app}\ferrumterm.exe
UninstallDisplayName=FerrumTerm v{#MyAppVersion}
WizardStyle=modern
WizardImageFile=assets\wizard-sidebar.bmp,assets\wizard-sidebar-200.bmp
WizardSmallImageFile=assets\wizard-small.bmp,assets\wizard-small-200.bmp
Compression=lzma2/ultra64
SolidCompression=yes
ChangesEnvironment=yes
VersionInfoVersion={#MyAppVersion}.0
VersionInfoCompany=FerrumTerm
VersionInfoProductName=FerrumTerm
VersionInfoProductVersion={#MyAppVersion}.0
VersionInfoDescription=FerrumTerm Terminal Emulator Setup

[Languages]
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
german.AdditionalTasks=Zusätzliche Aufgaben:
english.AdditionalTasks=Additional tasks:
german.DesktopIcon=Desktop-Verknüpfung erstellen
english.DesktopIcon=Create a desktop shortcut
german.AddToPath=FerrumTerm zur PATH-Umgebungsvariable hinzufügen (ferrumterm per Konsole starten)
english.AddToPath=Add FerrumTerm to PATH (launch ferrumterm from any terminal)
german.ExplorerMenu=Windows-Explorer-Kontextmenü „In FerrumTerm öffnen“ registrieren
english.ExplorerMenu=Register Windows Explorer context menu "Open in FerrumTerm"
german.LaunchApp=FerrumTerm jetzt starten
english.LaunchApp=Launch FerrumTerm now

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:AdditionalTasks}"
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:AdditionalTasks}"
Name: "explorermenu"; Description: "{cm:ExplorerMenu}"; GroupDescription: "{cm:AdditionalTasks}"

[Files]
Source: "{#MyExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\msix\licenses\SIL-OFL-1.1.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{group}\FerrumTerm"; Filename: "{app}\ferrumterm.exe"
Name: "{group}\{cm:UninstallProgram,FerrumTerm}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\FerrumTerm"; Filename: "{app}\ferrumterm.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\FerrumTerm"; ValueType: string; ValueName: ""; ValueData: "In FerrumTerm öffnen"; Flags: uninsdeletekey; Tasks: explorermenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\FerrumTerm"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\ferrumterm.exe,0"; Tasks: explorermenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\FerrumTerm\command"; ValueType: string; ValueName: ""; ValueData: """{app}\ferrumterm.exe"" --working-directory ""%V\."""; Tasks: explorermenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\FerrumTerm"; ValueType: string; ValueName: ""; ValueData: "In FerrumTerm öffnen"; Flags: uninsdeletekey; Tasks: explorermenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\FerrumTerm"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\ferrumterm.exe,0"; Tasks: explorermenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\FerrumTerm\command"; ValueType: string; ValueName: ""; ValueData: """{app}\ferrumterm.exe"" --working-directory ""%V\."""; Tasks: explorermenu

[Run]
Filename: "{app}\ferrumterm.exe"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent

[Code]
function GetEnvRootKey(): Integer;
begin
  if IsAdminInstallMode then
    Result := HKEY_LOCAL_MACHINE
  else
    Result := HKEY_CURRENT_USER;
end;

function GetEnvSubKey(): String;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

function NormalizePathEntry(const S: String): String;
begin
  Result := Trim(S);
  while (Length(Result) > 1) and (Result[Length(Result)] = '\') do
    Delete(Result, Length(Result), 1);
  Result := Lowercase(Result);
end;

procedure AddDirToPath(const Dir: String);
var
  RootKey: Integer;
  SubKey: String;
  ExistingPath: String;
  Remainder: String;
  Entry: String;
  NormalizedTarget: String;
  SemiPos: Integer;
  NewPath: String;
begin
  NormalizedTarget := NormalizePathEntry(Dir);
  if NormalizedTarget = '' then
    Exit;

  RootKey := GetEnvRootKey();
  SubKey := GetEnvSubKey();
  ExistingPath := '';
  RegQueryStringValue(RootKey, SubKey, 'Path', ExistingPath);

  Remainder := ExistingPath;
  while Remainder <> '' do
  begin
    SemiPos := Pos(';', Remainder);
    if SemiPos > 0 then
    begin
      Entry := Copy(Remainder, 1, SemiPos - 1);
      Delete(Remainder, 1, SemiPos);
    end
    else
    begin
      Entry := Remainder;
      Remainder := '';
    end;

    if NormalizePathEntry(Entry) = NormalizedTarget then
      Exit;
  end;

  NewPath := Trim(ExistingPath);
  if NewPath = '' then
    NewPath := Dir
  else if NewPath[Length(NewPath)] = ';' then
    NewPath := NewPath + Dir
  else
    NewPath := NewPath + ';' + Dir;

  if not RegWriteExpandStringValue(RootKey, SubKey, 'Path', NewPath) then
    Log(Format('Failed to add "%s" to PATH.', [Dir]));
end;

procedure RemoveDirFromPath(const Dir: String);
var
  RootKey: Integer;
  SubKey: String;
  ExistingPath: String;
  Remainder: String;
  Entry: String;
  NormalizedTarget: String;
  SemiPos: Integer;
  NewPath: String;
  Removed: Boolean;
begin
  NormalizedTarget := NormalizePathEntry(Dir);
  if NormalizedTarget = '' then
    Exit;

  RootKey := GetEnvRootKey();
  SubKey := GetEnvSubKey();
  if not RegQueryStringValue(RootKey, SubKey, 'Path', ExistingPath) then
    Exit;

  Remainder := ExistingPath;
  NewPath := '';
  Removed := False;

  while Remainder <> '' do
  begin
    SemiPos := Pos(';', Remainder);
    if SemiPos > 0 then
    begin
      Entry := Copy(Remainder, 1, SemiPos - 1);
      Delete(Remainder, 1, SemiPos);
    end
    else
    begin
      Entry := Remainder;
      Remainder := '';
    end;

    if NormalizePathEntry(Entry) = NormalizedTarget then
    begin
      Removed := True;
    end
    else if Trim(Entry) <> '' then
    begin
      if NewPath <> '' then
        NewPath := NewPath + ';';
      NewPath := NewPath + Entry;
    end;
  end;

  if Removed then
  begin
    if not RegWriteExpandStringValue(RootKey, SubKey, 'Path', NewPath) then
      Log(Format('Failed to remove "%s" from PATH.', [Dir]));
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddDirToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveDirFromPath(ExpandConstant('{app}'));
end;
