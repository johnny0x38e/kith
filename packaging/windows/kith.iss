#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef NumericVersion
  #define NumericVersion "0.1.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "stage"
#endif
#ifndef OutputDir
  #define OutputDir "dist"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "Kith-Desktop-setup"
#endif

[Setup]
AppId={{8E9A3A7E-4E2A-4D25-9C66-8A9E4E4A1E2B}
AppName=Kith
AppVersion={#AppVersion}
AppVerName=Kith {#AppVersion}
VersionInfoVersion={#NumericVersion}
AppPublisher=Kith
AppPublisherURL=https://github.com/johnny0x38e/kith
DefaultDirName={autopf}\Kith
DefaultGroupName=Kith
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#SourceDir}\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\kith-desktop.exe
UninstallDisplayName=Kith
CloseApplications=yes
CloseApplicationsFilter=*.exe
ChangesEnvironment=yes
#ifdef SetupIconFile
SetupIconFile={#SetupIconFile}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "Add kith CLI to PATH"; GroupDescription: "Command line:"

[Files]
Source: "{#SourceDir}\kith-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\kithd.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\kith.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\web\*"; DestDir: "{app}\web"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Kith"; Filename: "{app}\kith-desktop.exe"
Name: "{autodesktop}\Kith"; Filename: "{app}\kith-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\kith-desktop.exe"; Description: "{cm:LaunchProgram,Kith}"; Flags: nowait postinstall skipifsilent

[Code]
procedure GetEnvKey(var RootKey: Integer; var SubKey: string);
begin
  if IsAdminInstallMode then
  begin
    RootKey := HKLM;
    SubKey := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  end
  else
  begin
    RootKey := HKCU;
    SubKey := 'Environment';
  end;
end;

function NormalizeDir(const S: string): string;
begin
  Result := Uppercase(RemoveBackslashUnlessRoot(Trim(S)));
end;

procedure AddDirToPath(const Dir: string);
var
  RootKey: Integer;
  SubKey, OrigPath, Remainder, Entry, Target: string;
  SepPos: Integer;
begin
  GetEnvKey(RootKey, SubKey);
  if not RegQueryStringValue(RootKey, SubKey, 'Path', OrigPath) then
    OrigPath := '';

  Target := NormalizeDir(Dir);
  Remainder := OrigPath;
  while Remainder <> '' do
  begin
    SepPos := Pos(';', Remainder);
    if SepPos > 0 then
    begin
      Entry := Copy(Remainder, 1, SepPos - 1);
      Delete(Remainder, 1, SepPos);
    end
    else
    begin
      Entry := Remainder;
      Remainder := '';
    end;
    if NormalizeDir(Entry) = Target then
      Exit;
  end;

  if OrigPath = '' then
    OrigPath := Dir
  else if OrigPath[Length(OrigPath)] = ';' then
    OrigPath := OrigPath + Dir
  else
    OrigPath := OrigPath + ';' + Dir;

  RegWriteExpandStringValue(RootKey, SubKey, 'Path', OrigPath);
end;

procedure RemoveDirFromPath(const Dir: string);
var
  RootKey: Integer;
  SubKey, OrigPath, NewPath, Remainder, Entry, Target: string;
  SepPos: Integer;
  Changed: Boolean;
begin
  GetEnvKey(RootKey, SubKey);
  if not RegQueryStringValue(RootKey, SubKey, 'Path', OrigPath) then
    Exit;

  Target := NormalizeDir(Dir);
  NewPath := '';
  Remainder := OrigPath;
  Changed := False;

  while Remainder <> '' do
  begin
    SepPos := Pos(';', Remainder);
    if SepPos > 0 then
    begin
      Entry := Copy(Remainder, 1, SepPos - 1);
      Delete(Remainder, 1, SepPos);
    end
    else
    begin
      Entry := Remainder;
      Remainder := '';
    end;

    if NormalizeDir(Entry) = Target then
      Changed := True
    else if Trim(Entry) <> '' then
    begin
      if NewPath <> '' then
        NewPath := NewPath + ';';
      NewPath := NewPath + Entry;
    end;
  end;

  if Changed then
    RegWriteExpandStringValue(RootKey, SubKey, 'Path', NewPath);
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
