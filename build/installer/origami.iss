; Windows installer for the Origami app. build.ps1 feeds it ORIGAMI_VERSION, ORIGAMI_NUM_VERSION,
; ORIGAMI_ARCH, ORIGAMI_STAGE, ORIGAMI_SIGN_DIR and ORIGAMI_OUT through the environment; /DSign signs.

#define AppName "Origami"
#define AppVersion GetEnv("ORIGAMI_VERSION")
#define NumVersion GetEnv("ORIGAMI_NUM_VERSION")
#define Arch GetEnv("ORIGAMI_ARCH")
#define Stage GetEnv("ORIGAMI_STAGE")
#define OutDir GetEnv("ORIGAMI_OUT")
#define SignDir GetEnv("ORIGAMI_SIGN_DIR")

[Setup]
; The same id for both architectures, so either installs over the other.
AppId={{1EC46053-31E6-486A-8AE3-C2DE12CE825F}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=James Braid
AppPublisherURL=https://github.com/irixfans/origami
VersionInfoVersion={#NumVersion}
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\app\Origami.exe
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
MinVersion=10.0.17763
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
SetupIconFile=..\..\apps\windows\Origami.App\Origami.ico
WizardStyle=modern
#ifdef Stale
; The upgrade test's older build is never published, so build it quickly.
Compression=zip/1
#else
Compression=lzma2
SolidCompression=yes
#endif
ChangesEnvironment=yes
CloseApplications=yes
RestartApplications=no
OutputDir={#OutDir}
OutputBaseFilename=origami-{#AppVersion}-windows-{#Arch}-setup
#ifdef Sign
; Signs the setup and the uninstaller it carries, with the command build.ps1 passes as /Ssigntool.
SignTool=signtool
SignedUninstaller=yes
; Each architecture's own stage directory, not the shared output one: ISCC writes the unsigned
; uninstaller there under one fixed name, so the two builds running side by side collided.
SignedUninstallerDir={#SignDir}
#endif

[Messages]
UninstalledAll=%1 was removed from your computer. Your machine library was not touched.

[Tasks]
Name: addtopath; Description: "Add the origami command to PATH"

[InstallDelete]
; Only over our own install: a chosen folder like C:\Tools may hold someone else's bin.
Type: filesandordirs; Name: "{app}\app"; Check: OurInstall
Type: filesandordirs; Name: "{app}\bin"; Check: OurInstall
Type: filesandordirs; Name: "{app}\libexec"; Check: OurInstall
Type: filesandordirs; Name: "{app}\share"; Check: OurInstall

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\app\Origami.exe"; WorkingDir: "{app}\app"

[Run]
Filename: "{app}\app\Origami.exe"; WorkingDir: "{app}\app"; Description: "Start {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
function RegOpenKeyExW(Key: Cardinal; SubKey: String; Options, Sam: Cardinal; var Handle: Cardinal): Longint;
  external 'RegOpenKeyExW@advapi32.dll stdcall';
function RegQueryValueExW(Key: Cardinal; Name: String; Reserved: Cardinal; var ValueType: Cardinal; Data, Size: Cardinal): Longint;
  external 'RegQueryValueExW@advapi32.dll stdcall';
function RegCloseKey(Key: Cardinal): Longint;
  external 'RegCloseKey@advapi32.dll stdcall';

function OurInstall: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\unins000.exe'));
end;

function EnvKey: String;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

{ The registry type of Path (1 string, 2 expandable), or 2 when it has none. }
function PathType: Cardinal;
var
  Root, Key: Cardinal;
begin
  Result := 2;
  if IsAdminInstallMode then Root := $80000002 else Root := $80000001;
  if RegOpenKeyExW(Root, EnvKey, 0, $20019, Key) = 0 then
  begin
    if RegQueryValueExW(Key, 'Path', 0, Result, 0, 0) <> 0 then
      Result := 2;
    RegCloseKey(Key);
  end;
end;

function Norm(S: String): String;
begin
  StringChangeEx(S, '%LOCALAPPDATA%', GetEnv('LOCALAPPDATA'), True);
  Result := Lowercase(Trim(S));
  while (Length(Result) > 3) and (Result[Length(Result)] = '\') do
    Delete(Result, Length(Result), 1);
end;

{ What `origami ps` says is running; False when there is none in Dir or it cannot say. }
function RunningList(Dir: String; var Listed: String): Boolean;
var
  Output: TExecOutput;
  Code, I: Integer;
begin
  Result := False;
  Listed := '';
  if not FileExists(Dir + '\bin\origami.exe') then
    Exit;
  try
    if ExecAndCaptureOutput(Dir + '\bin\origami.exe', 'ps --json', '', SW_HIDE, ewWaitUntilTerminated, Code, Output) and (Code = 0) then
    begin
      for I := 0 to GetArrayLength(Output.StdOut) - 1 do
        Listed := Listed + Output.StdOut[I];
      Result := True;
    end;
  except
    Log('Could not list running machines: ' + GetExceptionMessage);
  end;
end;

{ Whether a machine runs from Dir: a QEMU process, or a bin\origami.exe that `ps` lists, since Iris
  runs inside one. Before 0.9.0 there is no `ps`, so any bin\origami.exe counts. }
function MachineRunning(Dir: String): Boolean;
var
  Locator, Service, Found, Process, Path: Variant;
  I, Id: Integer;
  Exe, Listed: String;
  Known: Boolean;
begin
  Result := False;
  if Dir = '' then
    Exit;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    { Ask `ps` first: the query must not see that probe, which an old version would count. }
    Known := RunningList(Dir, Listed);
    Found := Service.ExecQuery('SELECT ProcessId, ExecutablePath FROM Win32_Process WHERE Name LIKE ''qemu-system-%'' OR Name = ''origami.exe''');
    for I := 0 to Found.Count - 1 do
    begin
      Process := Found.ItemIndex(I);
      Path := Process.ExecutablePath;
      if not VarIsNull(Path) then
      begin
        Exe := Path;
        Exe := Lowercase(Exe);
        Id := Process.ProcessId;
        if (Pos(Norm(Dir) + '\', Exe) = 1) and
          ((Pos('\qemu-system-', Exe) > 0) or ((Pos('\bin\origami.exe', Exe) > 0) and
          (not Known or (Pos('"pid":' + IntToStr(Id) + ',', Listed) > 0)))) then
          Result := True;
      end;
    end;
  except
    Log('Could not look for running machines: ' + GetExceptionMessage);
    Result := RunningList(Dir, Listed) and (Pos('"pid":', Listed) > 0);
  end;
end;

function PowerOffMessage(Dir: String): String;
var
  P: Integer;
  Json, Name, Names: String;
begin
  RunningList(Dir, Json);
  Names := '';
  repeat
    P := Pos('"name":"', Json);
    if P > 0 then
    begin
      Delete(Json, 1, P + 7);
      Name := '';
      while (Json <> '') and (Json[1] <> '"') do
      begin
        if Json[1] = '\' then
          Delete(Json, 1, 1);
        Name := Name + Json[1];
        Delete(Json, 1, 1);
      end;
      if (Name <> '') and (Names <> '') then
        Names := Names + ', ';
      Names := Names + Name;
    end;
  until P = 0;
  if Names = '' then
    Result := 'Power off your machines before you update.'
  else
    Result := 'Power off these machines before you update: ' + Names + '.';
end;

{ Where an install that shows no wizard is going. }
function SilentDir: String;
begin
  Result := ExpandConstant('{param:DIR|}');
  if Result = '' then
    RegQueryStringValue(HKA, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{1EC46053-31E6-486A-8AE3-C2DE12CE825F}_is1',
      'Inno Setup: App Path', Result);
end;

{ Refused here because Inno shows a box for PrepareToInstall's answer even when silent. }
function InitializeSetup: Boolean;
begin
  Result := not (WizardSilent and MachineRunning(SilentDir));
  if not Result then
    Log('Power off your machines before you update.');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Dir: String;
begin
  Result := '';
  Dir := ExpandConstant('{app}');
  while (Result = '') and MachineRunning(Dir) do
  begin
    { Reached silently only if InitializeSetup looked elsewhere; Inno would box a returned message. }
    if WizardSilent then
    begin
      Log(PowerOffMessage(Dir));
      Abort;
    end;
    if MsgBox(PowerOffMessage(Dir), mbError, MB_RETRYCANCEL) <> IDRETRY then
      Result := PowerOffMessage(Dir);
  end;
end;

{ Path without any entry equal to Dir; empty segments stay. }
function WithoutDir(Path, Dir: String): String;
var
  Rest, Item: String;
  P: Integer;
  Last: Boolean;
begin
  Result := '';
  Rest := Path;
  repeat
    P := Pos(';', Rest);
    Last := P = 0;
    if Last then
      Item := Rest
    else
    begin
      Item := Copy(Rest, 1, P - 1);
      Rest := Copy(Rest, P + 1, Length(Rest));
    end;
    if (Item = '') or (Norm(Item) <> Norm(Dir)) then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Item;
    end;
  until Last;
end;

procedure SetPathEntry(Add: Boolean);
var
  Old, New, Dir: String;
  Kind: Cardinal;
begin
  Dir := ExpandConstant('{app}\bin');
  if not RegQueryStringValue(HKA, EnvKey, 'Path', Old) then
    Old := '';
  Kind := PathType;
  New := WithoutDir(Old, Dir);
  if Add then
  begin
    if (New <> '') and (New[Length(New)] <> ';') then
      New := New + ';';
    New := New + Dir;
  end;
  if New = Old then
    Exit;
  if Kind = 1 then
    RegWriteStringValue(HKA, EnvKey, 'Path', New)
  else
    RegWriteExpandStringValue(HKA, EnvKey, 'Path', New);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SetPathEntry(WizardIsTaskSelected('addtopath'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    SetPathEntry(False);
end;
