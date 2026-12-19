[Setup]
AppId=io.github.SteoXX.Axiom
AppName=Axiom
AppVersion={#Version}
VersionInfoVersion={#Version}.0
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Axiom
DisableDirPage=yes
DisableProgramGroupPage=yes
SetupIconFile=axiom.ico
UninstallDisplayIcon={app}\axiom.ico
CloseApplications=no
RestartApplications=no
OutputBaseFilename=Axiom-{#Version}-windows-x64
Compression=lzma2

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"

[CustomMessages]
english.WebView=Install Microsoft Edge WebView2 Evergreen Runtime and retry.
italian.WebView=Installa Microsoft Edge WebView2 Evergreen Runtime e riprova.
english.InUse=Choose Quit Axiom and wait for all windows and engines to exit before proceeding.
italian.InUse=Esci da Axiom e attendi la chiusura di tutte le finestre e dei motori prima di procedere.

[Files]
Source: "{#Binary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "axiom.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Axiom"; Filename: "{app}\axiom-desktop.exe"; IconFilename: "{app}\axiom.ico"

[Code]
{ Pass registry constants directly. Inno 6 does not expose HKEY as a script type. }
const
  WebViewClient = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function HasRuntime(Machine: Boolean): Boolean;
var
  Value: String;
  Parsed: Int64;
begin
  if Machine then
    Result := RegQueryStringValue(HKLM32, WebViewClient, 'pv', Value)
  else
    Result := RegQueryStringValue(HKCU, WebViewClient, 'pv', Value);
  if Result then
    Result := StrToVersion(Value, Parsed) and (Parsed > 0);
end;

function Available(): Boolean;
var
  Path: String;
  Probe: TFileStream;
begin
  Path := ExpandConstant('{app}\axiom-desktop.exe');
  Result := True;
  if FileExists(Path) then
    try
      { Open the existing file for exclusive read/write without truncating it. }
      Probe := TFileStream.Create(Path, $0012);
      Probe.Free;
    except
      Result := False;
    end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not (HasRuntime(True) or HasRuntime(False)) then
    Result := CustomMessage('WebView')
  else if not Available() then
    Result := CustomMessage('InUse');
end;

function InitializeUninstall(): Boolean;
begin
  Result := Available();
  if not Result then
    SuppressibleMsgBox(CustomMessage('InUse'), mbError, MB_OK, IDOK);
end;
