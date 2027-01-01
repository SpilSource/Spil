; Inno Setup 6.3+. Pass /DVersion, /DTarget, /DAgent and /O (docs/distribution.md).
#ifndef Version
  #error Release version required
#endif
#ifndef Agent
  #error Absolute path to the release agent required
#endif

[Setup]
AppId=Spil.DesktopAgent
AppName=Spil Agent
AppVersion={#Version}
OutputBaseFilename=spil-agent-{#Version}-{#Target}-setup
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Spil
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\spil-agent.exe
#if Target == "x86_64-pc-windows-msvc"
ArchitecturesAllowed=x64os
#elif Target == "aarch64-pc-windows-msvc"
ArchitecturesAllowed=arm64
#else
  #error Unsupported Windows target
#endif
ArchitecturesInstallIn64BitMode=win64

[Files]
Source: "{#Agent}"; DestDir: "{app}"; DestName: "spil-agent.exe"; Flags: ignoreversion
Source: "..\..\docs\distribution.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\..\docs\audio-platforms.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\..\docs\pairing.md"; DestDir: "{app}\docs"; Flags: ignoreversion

[Icons]
; Keep the console available for manual pairing, but hide it at interactive login.
Name: "{userstartup}\Spil Agent"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; WorkingDir: "{app}"; IconFilename: "{app}\spil-agent.exe"; Parameters: "-NoProfile -NonInteractive -WindowStyle Hidden -Command ""Start-Process -FilePath '.\spil-agent.exe' -ArgumentList 'run --machine {code:MachineId} --paired' -WindowStyle Hidden"""; Flags: runminimized

[Code]
var
  MachinePage: TInputQueryWizardPage;

procedure InitializeWizard;
begin
  MachinePage := CreateInputQueryPage(wpWelcome, 'Spil machine ID',
    'Use the ID configured on your hub.',
    'After installation, pair this PC from PowerShell as the same user. ' +
    'See docs\distribution.md in the application folder. The agent starts at your next login.');
  MachinePage.Add('Machine ID:', False);
  MachinePage.Values[0] := GetPreviousData('MachineId', 'desk-windows');
end;

function MachineId(Param: String): String;
begin
  Result := MachinePage.Values[0];
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Id: String;
  I: Integer;
begin
  Result := True;
  if CurPageID <> MachinePage.ID then Exit;
  Id := MachineId('');
  Result := (Length(Id) >= 1) and (Length(Id) <= 64);
  for I := 1 to Length(Id) do
    if Pos(Id[I], 'abcdefghijklmnopqrstuvwxyz0123456789_-') = 0 then
      Result := False;
  if not Result then
    SuppressibleMsgBox('Use 1-64 lowercase letters, digits, underscores or hyphens.',
      mbError, MB_OK, IDOK);
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'MachineId', MachineId(''));
end;
