#define MyAppName "Caffeinate"
#define MyAppVersion "1.0.0"
#define MyAppPublisher "Port Windows de caffeinate.c (Apple, APSL 2.0)"
#define MyAppExeName "caffeinate.exe"

; Mode "utilisateur" inspiré de PortableApps : aucun droit admin, ni à
; l'installation ni à l'exécution. Tout est écrit dans %LOCALAPPDATA% et
; dans HKCU\Environment (PATH utilisateur), jamais dans Program Files / HKLM.

[Setup]
AppId={{D344E295-CE82-447F-820E-2E5AEFAB75E3}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=APSL-2.0.txt
OutputDir=.
OutputBaseFilename=caffeinate-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ChangesEnvironment=yes
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName} {#MyAppVersion}
MinVersion=10.0

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "caffeinate.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "APSL-2.0.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE-MIT.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Documentation"; Filename: "{app}\README.txt"
Name: "{group}\Désinstaller {#MyAppName}"; Filename: "{uninstallexe}"

[Code]
const
  EnvironmentKey = 'Environment';  { HKCU\Environment : aucun admin requis }

function TrimTrailingBackslash(const S: string): string;
begin
  Result := S;
  while (Length(Result) > 0) and (Result[Length(Result)] = '\') do
    SetLength(Result, Length(Result) - 1);
end;

function RemoveFromPath(const Path, Item: string): string;
var
  P: Integer;
  Token, Temp: string;
begin
  Result := '';
  Temp := Path;
  while Length(Temp) > 0 do
  begin
    P := Pos(';', Temp);
    if P > 0 then
    begin
      Token := Copy(Temp, 1, P - 1);
      Temp := Copy(Temp, P + 1, Length(Temp));
    end
    else
    begin
      Token := Temp;
      Temp := '';
    end;
    if CompareText(Trim(Token), Item) <> 0 then
    begin
      if Result <> '' then Result := Result + ';';
      Result := Result + Token;
    end;
  end;
end;

function AddToPath(const Path, Item: string): string;
begin
  if Trim(Path) = '' then
    Result := Item
  else if Pos(';' + Uppercase(Item) + ';', ';' + Uppercase(Path) + ';') > 0 then
    Result := Path
  else
    Result := Path + ';' + Item;
end;

procedure UpdatePath(const Removing: Boolean);
var
  OldValue, NewValue, Item: string;
begin
  Item := TrimTrailingBackslash(ExpandConstant('{app}'));
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', OldValue) then
    OldValue := '';

  if Removing then
    NewValue := RemoveFromPath(OldValue, Item)
  else
    NewValue := AddToPath(OldValue, Item);

  if NewValue <> OldValue then
    RegWriteStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', NewValue);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then UpdatePath(False);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then UpdatePath(True);
end;
