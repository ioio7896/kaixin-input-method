const
  UserEntry = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{2B91F956-7D55-4D85-B3A6-456A4A5DBB84}-User_is1';
  OldEntry = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#KXBaseAppName}';

var
  ComponentChecksReady: Boolean;
  MaintenanceStarted: Boolean;
  InstallRapidOcrPayloadComponent: Boolean;
  SetupHealthCheckFailed: Boolean;
  WaitingForLogin: Boolean;
  Upgrading: Boolean;
  MigratingPreviousUserInstall: Boolean;
  LegacyDllParams: string;
  StaleHostsChecked, StaleHostsFound: Boolean;
  LockedIdenticalFiles: TStringList;
  PreviousInstallDir: string;

function ActiveSetupVersion(Param: string): string;
begin
  Result := '{#KXAppVersion}';
  StringChange(Result, '.', ',');
end;

function NormalizeInstallPath(const Path: string): string;
var
  Normalized: string;
begin
  Normalized := Trim(Path);
  StringChange(Normalized, '/', '\');
  if Normalized <> '' then
    Normalized := ExpandFileName(Normalized);
  Result := RemoveBackslashUnlessRoot(Normalized);
end;

function MatchesTrustedInstallPath(const Candidate, Trusted: string): Boolean;
var
  NormTrusted: string;
begin
  NormTrusted := NormalizeInstallPath(Trusted);
  Result := (NormTrusted <> '') and (CompareText(Candidate, NormTrusted) = 0);
end;

function IsTrustedInstallDir(const Path: string): Boolean;
var
  Candidate: string;
  EnvPf86, EnvPf, EnvLocal: string;
begin
  Candidate := NormalizeInstallPath(Path);
  Result := False;
  if Candidate = '' then
    exit;
#if KXMachineInstall
  if MatchesTrustedInstallPath(Candidate, ExpandConstant('{commonpf32}\kaixin')) then begin
    Result := True;
    exit;
  end;
  if MatchesTrustedInstallPath(Candidate, ExpandConstant('{commonpf64}\kaixin')) then begin
    Result := True;
    exit;
  end;
  EnvPf86 := GetEnv('ProgramFiles(x86)');
  if (EnvPf86 <> '') and MatchesTrustedInstallPath(Candidate, AddBackslash(EnvPf86) + 'kaixin') then begin
    Result := True;
    exit;
  end;
  EnvPf := GetEnv('ProgramFiles');
  if (EnvPf <> '') and MatchesTrustedInstallPath(Candidate, AddBackslash(EnvPf) + 'kaixin') then begin
    Result := True;
    exit;
  end;
#else
  if MatchesTrustedInstallPath(Candidate, ExpandConstant('{localappdata}\Programs\kaixin')) then begin
    Result := True;
    exit;
  end;
  EnvLocal := GetEnv('LOCALAPPDATA');
  if (EnvLocal <> '') and MatchesTrustedInstallPath(Candidate, AddBackslash(EnvLocal) + 'Programs\kaixin') then begin
    Result := True;
    exit;
  end;
#endif
end;

function InstalledComponentDiffers(const ComponentName: string; const ExpectedId: string): Boolean;
var
  InstalledId: string;
begin
  if ExpectedId = '' then
  begin
    Result := True;
    exit;
  end;
  if ExpectedId = 'absent' then
  begin
    Result := False;
    exit;
  end;
  InstalledId := GetIniString(
    'components', ComponentName, '', ExpandConstant('{app}\component_manifest.ini'));
  Result := CompareText(InstalledId, ExpectedId) <> 0;
end;

procedure InitializeComponentChecks();
begin
  if ComponentChecksReady then
    exit;
  InstallRapidOcrPayloadComponent := InstalledComponentDiffers('rapidocr_payload', '{#KXComponentRapidOcrPayload}');
  ComponentChecksReady := True;
end;

function QueryInstallDisplayVersion(RootKey: Integer; const UninstallKey: string; var Version: string; var InstallLocation: string): Boolean;
begin
  Version := '';
  InstallLocation := '';
  Result := RegQueryStringValue(RootKey, UninstallKey, 'DisplayVersion', Version);
  RegQueryStringValue(RootKey, UninstallKey, 'InstallLocation', InstallLocation);
end;

function QueryInstallByDisplayName(RootKey: Integer; var Version: string; var InstallLocation: string): Boolean;
begin
  Version := '';
  InstallLocation := '';
  Result := QueryInstallDisplayVersion(
    RootKey,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#KXBaseAppName}',
    Version,
    InstallLocation
  );
end;

function QueryMachineInstall(var Version: string; var InstallLocation: string): Boolean;
begin
  Result := QueryInstallDisplayVersion(
    HKLM64,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{2B91F956-7D55-4D85-B3A6-456A4A5DBB84}_is1',
    Version,
    InstallLocation
  );
  if not Result then
    Result := QueryInstallByDisplayName(HKLM64, Version, InstallLocation);
  if not Result then
    Result := QueryInstallDisplayVersion(HKLM32, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{2B91F956-7D55-4D85-B3A6-456A4A5DBB84}_is1', Version, InstallLocation);
  if not Result then
    Result := QueryInstallByDisplayName(HKLM32, Version, InstallLocation);
end;

#if KXMachineInstall
function DesktopShellWindow(): HWND;
  external 'GetShellWindow@user32.dll stdcall';
function DesktopWindowProcessId(Wnd: HWND; var ProcessId: LongWord): LongWord;
  external 'GetWindowThreadProcessId@user32.dll stdcall';

function DesktopUserSid(): string;
var
  Pid: LongWord;
  Locator, Services, Shell, Owner: Variant;
begin
  Result := '';
  Pid := 0;
  DesktopWindowProcessId(DesktopShellWindow(), Pid);
  if Pid = 0 then exit;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Services := Locator.ConnectServer('.', 'root\CIMV2');
    Shell := Services.Get('Win32_Process.Handle="' + IntToStr(Pid) + '"');
    Owner := Shell.ExecMethod_('GetOwnerSid');
    if Owner.ReturnValue = 0 then Result := Owner.Sid;
  except
    Log('Could not resolve the desktop shell owner: ' + GetExceptionMessage);
  end;
end;
#endif

function QueryUserInstall(var Version: string; var InstallLocation: string): Boolean;
var
  Sid: string;
  Code: Integer;
begin
#if KXMachineInstall
  Sid := DesktopUserSid();
  if Sid <> '' then begin
    Result := QueryInstallDisplayVersion(HKEY_USERS_32, Sid + '\' + UserEntry, Version, InstallLocation);
    if not Result then Result := QueryInstallDisplayVersion(HKEY_USERS_64, Sid + '\' + UserEntry, Version, InstallLocation);
    if not Result then Result := QueryInstallDisplayVersion(HKEY_USERS_32, Sid + '\' + OldEntry, Version, InstallLocation);
    if not Result then Result := QueryInstallDisplayVersion(HKEY_USERS_64, Sid + '\' + OldEntry, Version, InstallLocation);
    exit;
  end;
  { When WMI or the shell is unavailable, check under the original installer's token. }
  Version := '';
  InstallLocation := '';
  Result := ExecAsOriginalUser(ExpandConstant('{sys}\reg.exe'),
    'query "HKCU\' + UserEntry + '" /v DisplayVersion', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
  if not Result then
    Result := ExecAsOriginalUser(ExpandConstant('{sys}\reg.exe'),
      'query "HKCU\' + OldEntry + '" /v DisplayVersion', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
#else
  Result := QueryInstallDisplayVersion(HKCU32, UserEntry, Version, InstallLocation);
  if not Result then Result := QueryInstallDisplayVersion(HKCU64, UserEntry, Version, InstallLocation);
  if not Result then Result := QueryInstallDisplayVersion(HKCU32, OldEntry, Version, InstallLocation);
  if not Result then Result := QueryInstallDisplayVersion(HKCU64, OldEntry, Version, InstallLocation);
#endif
end;

function PreferredInstallDir(Param: string): string;
begin
  if PreviousInstallDir <> '' then Result := PreviousInstallDir
#if KXMachineInstall
  else Result := ExpandConstant('{commonpf32}\kaixin');
#else
  else Result := ExpandConstant('{localappdata}\Programs\kaixin');
#endif
end;

procedure RemoveSupersededEntry(RootKey: Integer; const Key: string);
var
  Version, Location: string;
begin
  if QueryInstallDisplayVersion(RootKey, Key, Version, Location) and
      (Location <> '') and (CompareText(NormalizeInstallPath(Location), ExpandConstant('{app}')) = 0) then
    if not RegDeleteKeyIncludingSubkeys(RootKey, Key) then
      Log('Could not remove superseded uninstall entry: ' + Key);
end;

procedure FinishScopeUpgrade();
begin
  if not Upgrading or not (CurrentUserHealthy or WaitingForLogin) then exit;
#if KXMachineInstall
  RemoveSupersededEntry(HKLM32, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{2B91F956-7D55-4D85-B3A6-456A4A5DBB84}_is1');
  RemoveSupersededEntry(HKLM32, OldEntry);
  RemoveSupersededEntry(HKLM64, OldEntry);
#else
  RemoveSupersededEntry(HKCU32, OldEntry);
  RemoveSupersededEntry(HKCU64, OldEntry);
#endif
end;

function QueryCurrentScopeInstall(var Version: string; var InstallLocation: string): Boolean;
begin
#if KXMachineInstall
  Result := QueryMachineInstall(Version, InstallLocation);
#else
  Result := QueryUserInstall(Version, InstallLocation);
#endif
end;

function QueryOtherScopeInstall(var Version: string; var InstallLocation: string): Boolean;
begin
#if KXMachineInstall
  Result := QueryUserInstall(Version, InstallLocation);
#else
  Result := QueryMachineInstall(Version, InstallLocation);
#endif
end;

function TakeVersionPart(var Version: string): string;
var
  Dot: Integer;
begin
  Dot := Pos('.', Version);
  if Dot > 0 then
  begin
    Result := Copy(Version, 1, Dot - 1);
    Delete(Version, 1, Dot);
  end
  else
  begin
    Result := Version;
    Version := '';
  end;
end;

function LeadingVersionNumber(const Part: string): Integer;
var
  I: Integer;
  Digits: string;
begin
  Digits := '';
  for I := 1 to Length(Part) do
  begin
    if (Part[I] >= '0') and (Part[I] <= '9') then
      Digits := Digits + Part[I]
    else
      break;
  end;
  Result := StrToIntDef(Digits, 0);
end;

function CompareVersionTexts(LeftVersion: string; RightVersion: string): Integer;
var
  I: Integer;
  LeftPart: Integer;
  RightPart: Integer;
begin
  Result := 0;
  for I := 1 to 4 do
  begin
    LeftPart := LeadingVersionNumber(TakeVersionPart(LeftVersion));
    RightPart := LeadingVersionNumber(TakeVersionPart(RightVersion));
    if LeftPart > RightPart then
    begin
      Result := 1;
      exit;
    end;
    if LeftPart < RightPart then
    begin
      Result := -1;
      exit;
    end;
  end;
end;

procedure RemoveCurrentUserData();
var
  AppDir, SetupExe, RunnerExe, Params: string;
  ResultCode: Integer;
begin
  AppDir := ExpandConstant('{app}');
  SetupExe := AddBackslash(AppDir) + 'srf_ime_setup.exe';
  RunnerExe := ExpandConstant('{tmp}\kaixin-setup-uninstall.exe');
  if not FileCopy(SetupExe, RunnerExe, False) then
    RunnerExe := SetupExe;
  Params := 'uninstall-user --root "' + AppDir + '"';
#if KXMachineInstall
  Params := Params + ' --from-machine-uninstaller --skip-registration';
#endif
  if not ExecAndLogOutput(RunnerExe,
    Params, AppDir, SW_HIDE, ewWaitUntilTerminated, ResultCode, nil) or
    (ResultCode <> 0) then begin
    Log('Current-user uninstall cleanup failed. Code=' + IntToStr(ResultCode));
    if not UninstallSilent then
      MsgBox('未能完成用户数据清理或恢复微软拼音，请重试卸载。', mbError, MB_OK);
    Abort;
  end;
end;

function InstallScopeName(): string;
begin
#if KXMachineInstall
  Result := '管理员版';
#else
  Result := '用户版';
#endif
end;

function OtherInstallScopeName(): string;
begin
#if KXMachineInstall
  Result := '用户版';
#else
  Result := '管理员版';
#endif
end;

function InitializeSetupShared(): Boolean;
var
  CurrentVersion: string;
  CurrentLocation: string;
  OtherVersion: string;
  OtherLocation: string;
  VersionCompare: Integer;
  MessageText: string;
begin
  Result := True;
  SetupHealthCheckFailed := False;

  if WizardSilent and (ExpandConstant('{param:ACCEPTTERMS|0}') <> '1') then
  begin
    Log('Silent installation requires /ACCEPTTERMS=1 to accept the installation terms.');
    Result := False;
    exit;
  end;

  if QueryOtherScopeInstall(OtherVersion, OtherLocation) then
  begin
#if KXMachineInstall
    { Install system files in Program Files. The new setup helper handles the old
      per-user registration in the interactive user's session after deployment. }
    Upgrading := True;
    MigratingPreviousUserInstall := True;
    Log('Detected previous per-user install; migrating without running its uninstaller.');
#else
    MessageText := '检测到已安装开心输入法' + OtherInstallScopeName() + '。' + #13#10;
    if OtherVersion <> '' then MessageText := MessageText + '版本：' + OtherVersion + #13#10;
    if OtherLocation <> '' then MessageText := MessageText + '位置：' + OtherLocation + #13#10;
    MessageText := MessageText + #13#10 +
      '请直接运行新版' + OtherInstallScopeName() + '安装包升级，个人词库、设置和历史记录会保留。';
    Log('Found conflicting Kaixin IME install in the other scope. Version=' + OtherVersion + ' Location=' + OtherLocation);
    if not WizardSilent then
      MsgBox(MessageText, mbError, MB_OK);
    Result := False;
    exit;
#endif
  end;

  if QueryCurrentScopeInstall(CurrentVersion, CurrentLocation) then
  begin
    Upgrading := True;
    if (CurrentLocation <> '') and IsTrustedInstallDir(CurrentLocation) then
      PreviousInstallDir := NormalizeInstallPath(CurrentLocation);
    VersionCompare := CompareVersionTexts('{#KXAppVersion}', CurrentVersion);
    if VersionCompare < 0 then
    begin
      Log('Detected downgrade install; continuing directly. Installed=' + CurrentVersion + ' New={#KXAppVersion}');
    end;
  end;
#if !KXMachineInstall
  if not Upgrading and not RegKeyExists(HKLM64,
    'SOFTWARE\Microsoft\CTF\TIP\{E5A91C40-7B2D-4F8A-9C11-8F3E6D2A1B00}\LanguageProfile\0x00000804\{A3F0B2C1-4D5E-6789-ABCD-EF0123456789}') then begin
    Log('The Chinese TSF profile requires machine registration.');
    if not WizardSilent then
      MsgBox('这台电脑需要首次注册开心输入法。请直接运行管理员版安装包完成安装。', mbInformation, MB_OK);
    Result := False;
  end;
#endif
end;

function InitializeUninstall(): Boolean;
begin
  Result := not UninstallSilent or (ExpandConstant('{param:CONFIRMDATAREMOVAL|0}') = '1');
  if not Result then
    Log('Silent uninstall requires /CONFIRMDATAREMOVAL=1 to confirm deletion of current-user data.');
end;

function WindowsGetTickCount(): LongWord;
  external 'GetTickCount@kernel32.dll stdcall';

#if KXMachineInstall
procedure SetDesktopMaintenanceValue(const Name, Data: string);
var
  Params: string;
  ResultCode: Integer;
begin
  if Data = '' then
    Params := 'delete "HKCU\' + KaixinStateRegKey + '" /v ' + Name + ' /f'
  else
    Params := 'add "HKCU\' + KaixinStateRegKey + '" /v ' + Name + ' /t REG_DWORD /d ' + Data + ' /f';
  if not ExecAsOriginalUser(ExpandConstant('{sys}\reg.exe'), Params, '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
    Log('Could not update the desktop maintenance flag ' + Name + '. Code=' + IntToStr(ResultCode));
end;
#endif

procedure SetInstallMaintenance(Enabled: Boolean);
begin
  if Enabled = MaintenanceStarted then exit;
  MaintenanceStarted := Enabled;
#if KXMachineInstall
  if Enabled then begin
    SetDesktopMaintenanceValue(KaixinInstallMaintenanceTickValue, '0x' + Format('%.8x', [WindowsGetTickCount()]));
    SetDesktopMaintenanceValue(KaixinInstallMaintenanceValue, '1');
  end else begin
    SetDesktopMaintenanceValue(KaixinInstallMaintenanceValue, '');
    SetDesktopMaintenanceValue(KaixinInstallMaintenanceTickValue, '');
  end;
#else
  if Enabled then begin
    RegWriteDWordValue(HKCU, KaixinStateRegKey, KaixinInstallMaintenanceTickValue,
      WindowsGetTickCount());
    RegWriteDWordValue(HKCU, KaixinStateRegKey, KaixinInstallMaintenanceValue, 1);
  end else begin
    RegDeleteValue(HKCU, KaixinStateRegKey, KaixinInstallMaintenanceValue);
    RegDeleteValue(HKCU, KaixinStateRegKey, KaixinInstallMaintenanceTickValue);
  end;
#endif
end;

procedure RememberRegisteredDll(RootKey: Integer; const SubKeyPrefix: string);
var
  DllPath: string;
begin
  if not RegQueryStringValue(RootKey,
    SubKeyPrefix + 'Software\Classes\CLSID\{E5A91C40-7B2D-4F8A-9C11-8F3E6D2A1B00}\InprocServer32',
    '', DllPath) then exit;
  DllPath := RemoveQuotes(Trim(DllPath));
  if (CompareText(ExtractFileExt(DllPath), '.dll') <> 0) or
      (Pos('"', DllPath) > 0) or (Pos('|', DllPath) > 0) or
      (Pos(#13, DllPath) > 0) or (Pos(#10, DllPath) > 0) then exit;
  if LegacyDllParams <> '' then LegacyDllParams := LegacyDllParams + '|';
  LegacyDllParams := LegacyDllParams + DllPath;
end;

function NativePowerShell(Param: string): string;
begin
  Result := ExpandConstant('{sysnative}\WindowsPowerShell\v1.0\powershell.exe');
  if not FileExists(Result) then
    Result := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
end;

function GetStaleHostsParams(Param: string): string;
begin
  Result := '-NoProfile -ExecutionPolicy Bypass -File "' +
    ExpandConstant('{app}\restart_stale_hosts.ps1') + '" -InstallationRoot "' + ExpandConstant('{app}') + '"';
  if LegacyDllParams <> '' then Result := Result + ' -PreviousDllPaths "' + LegacyDllParams + '"';
end;

function OfferStaleHosts(): Boolean;
var
  Code: Integer;
begin
  Result := False;
  if WizardSilent or not Upgrading or not CurrentUserHealthy then exit;
  if not StaleHostsChecked then begin
    StaleHostsChecked := True;
    StaleHostsFound := ExecAsOriginalUser(NativePowerShell(''),
      GetStaleHostsParams('') + ' -DetectOnly', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 20);
  end;
  Result := StaleHostsFound;
end;

function GetCustomSetupExitCode(): Integer;
begin
  Result := 0;
  if SetupHealthCheckFailed then Result := 10;
#if KXMachineInstall
  if DeferredFinish and not SetupHealthCheckFailed then Result := 3010;
#endif
end;

function BuildFinishedSummary(): string;
begin
  if WaitingForLogin then
    Result := '开心输入法已部署。用户下次登录时会启用输入法。'
  else if SetupHealthCheckFailed or not CurrentUserHealthy then
    Result := '当前用户的输入法启用或引擎自检未通过。请从开始菜单运行「修复开心输入法」，或查看 %LOCALAPPDATA%\kaixin\install_user.log。'
  else if Upgrading then
    Result := '开心输入法已升级，个人词库和设置已保留，无需重启电脑。' + #13#10 + #13#10 +
      '新启动的应用会使用新版。正在使用旧版的应用可以继续使用，下次打开时会自动切换。'
  else
    Result := '开心输入法已启用，无需重启电脑。按 Win + 空格选择开心输入法。';
  if '{#KXIncludeOcr}' = '1' then Result := Result + #13#10 + #13#10 + 'OCR 扩展已安装。';
  if '{#KXIncludeTranslation}' = '1' then Result := Result + #13#10 + '翻译功能可连接外部翻译程序。';
end;

{ The installer can evaluate checks without a current file context.
  Compare the explicit manifest path used by both setup variants. }
function ShouldCopyFile(const RelativeName: string): Boolean;
begin
  Result := True;
  if LockedIdenticalFiles <> nil then
    Result := LockedIdenticalFiles.IndexOf(RelativeName) < 0;
end;

function CheckOccupiedFiles(const AppDir: string): string;
var
  Lines: TArrayOfString;
  I: Integer;
  Line, RelativeName, Dest, Hash: string;
  Stream: TFileStream;
begin
  Result := '';
  ExtractTemporaryFile('package_manifest.sha256');
  if not LoadStringsFromFile(ExpandConstant('{tmp}\package_manifest.sha256'), Lines) then begin
    Result := '无法读取新版文件清单。请重新运行安装包。';
    exit;
  end;
  if LockedIdenticalFiles = nil then LockedIdenticalFiles := TStringList.Create();
  LockedIdenticalFiles.Clear();
  InitializeComponentChecks();
  for I := 0 to GetArrayLength(Lines) - 1 do begin
    Line := Lines[I];
    if Copy(Line, 65, 2) <> ' *' then continue;
    RelativeName := Copy(Line, 67, Length(Line));
    StringChange(RelativeName, '/', '\');
    if CompareText(RelativeName, 'current_runtime_payload.txt') = 0 then continue;
    if (Pos('rapidocrlite\', Lowercase(RelativeName)) = 1) and
       not InstallRapidOcrPayloadComponent then continue;
    Dest := AddBackslash(AppDir) + RelativeName;
    if not FileExists(Dest) then continue;
    try
      { Opening an existing file for write never truncates it. Running binaries
        and memory-mapped model files may still be held by an older session. }
      Stream := TFileStream.Create(Dest, fmOpenReadWrite or fmShareDenyNone);
      Stream.Free();
    except
      Hash := '';
      try
        Hash := GetSHA256OfFile(Dest);
      except
        Log('Cannot read occupied file: ' + Dest);
      end;
      if CompareText(Hash, Copy(Line, 1, 64)) = 0 then
        LockedIdenticalFiles.Add(RelativeName)
      else begin
        Result := '无法更新正在使用或不可写的文件：' + Dest + #13#10 +
          '请保存相关工作并关闭使用该文件的软件。如有其他账户正在使用旧版，请在相应会话中处理。然后点击「重试」。';
        exit;
      end;
    end;
  end;
end;

function PrepareUpgradeFiles(const AppDir, HelperExe: string): string;
var
  Params: string;
  ResultCode: Integer;
  Launched: Boolean;
begin
  Params := 'stop-processes --for-upgrade --root "' + AppDir + '"';
  Launched := False;
#if KXMachineInstall
  if MigratingPreviousUserInstall then Params := Params + ' --include-legacy-user';
  Launched := ExecAsOriginalUser(HelperExe, Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
#endif
  if not Launched then
    Launched := Exec(HelperExe, Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  if not Launched then begin
    Result := '无法启动升级助手：' + SysErrorMessage(ResultCode);
    exit;
  end;
  Log('Upgrade helper exit code=' + IntToStr(ResultCode) + ' root=' + AppDir);
  if (ResultCode <> 0) and (ResultCode <> 12) then begin
    Result := '检查旧版进程时发生错误（退出码 ' + IntToStr(ResultCode) + '）。';
    exit;
  end;
  Result := CheckOccupiedFiles(AppDir);
  if (Result = '') and (ResultCode = 12) then
    Result := '此安装目录的旧版引擎仍在运行：' + AppDir + #13#10 +
      '安装程序已请求它保存学习词并正常退出。请结束当前输入、等待片刻，再点击「重试」。';
end;

#if KXMachineInstall
function MarkerQueuedForRestart(const Marker, ValueName: string): Boolean;
var
  Operations, Entry: string;
  Start, I: Integer;
begin
  Result := False;
  if not RegQueryMultiStringValue(HKLM64, 'SYSTEM\CurrentControlSet\Control\Session Manager',
      ValueName, Operations) then exit;
  Operations := Operations + #0;
  Start := 1;
  for I := 1 to Length(Operations) do begin
    if Operations[I] <> #0 then continue;
    Entry := Copy(Operations, Start, I - Start);
    Start := I + 1;
    if (Copy(Entry, 1, 2) = '*1') or (Copy(Entry, 1, 2) = '*2') then Delete(Entry, 1, 2);
    if Copy(Entry, 1, 1) = '!' then Delete(Entry, 1, 1);
    if (Copy(Entry, 1, 4) = '\??\') or (Copy(Entry, 1, 4) = '\\?\') then Delete(Entry, 1, 4);
    if CompareText(Entry, Marker) = 0 then begin
      Result := True;
      exit;
    end;
  end;
end;
#endif

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
#if KXMachineInstall
  ShellSid: string;
#endif
  AppDir: string;
  HelperExe: string;
begin
  Result := '';
  AppDir := ExpandConstant('{app}');
  if not IsTrustedInstallDir(AppDir) then begin
    Log('Refusing untrusted installation directory: ' + AppDir);
    Result :=
      '不支持安装到非受信任的自定义目录：' + AppDir + #13#10 + #13#10 +
      '请使用' + InstallScopeName() + '的默认目录：' + #13#10 +
#if KXMachineInstall
      '  - ' + ExpandConstant('{commonpf32}\kaixin') + #13#10 +
      '  - ' + ExpandConstant('{commonpf64}\kaixin') + #13#10 +
#else
      '  - ' + ExpandConstant('{localappdata}\Programs\kaixin') + #13#10 + #13#10 +
#endif
      '请移除不合规的 /DIR 参数后重新运行安装程序。';
    exit;
  end;
#if KXMachineInstall
  { Inno checks all [Files] destinations itself. The active marker is published
    by the registration helper, so it also needs the previous-install check. }
  if MarkerQueuedForRestart(AddBackslash(AppDir) + 'current_runtime_payload.txt', 'PendingFileRenameOperations') or
     MarkerQueuedForRestart(AddBackslash(AppDir) + 'current_runtime_payload.txt', 'PendingFileRenameOperations2') then begin
    NeedsRestart := not WizardSilent;
    Result := 'Windows 仍需处理上次安装留下的输入法版本文件。请重启电脑，再重新打开本安装包。';
    exit;
  end;
#endif
  LegacyDllParams := '';
#if KXMachineInstall
  RememberRegisteredDll(HKLM64, '');
  RememberRegisteredDll(HKLM32, '');
  if MigratingPreviousUserInstall then begin
    ShellSid := DesktopUserSid();
    if ShellSid <> '' then begin
      RememberRegisteredDll(HKEY_USERS_64, ShellSid + '\');
      RememberRegisteredDll(HKEY_USERS_32, ShellSid + '\');
    end;
  end;
#else
  RememberRegisteredDll(HKCU64, '');
  RememberRegisteredDll(HKCU32, '');
#endif
  Upgrading := Upgrading or (LegacyDllParams <> '') or FileExists(ExpandConstant('{app}\srf_ime_setup.exe'));
  if not Upgrading then exit;
  SetInstallMaintenance(True);
  try
    ExtractTemporaryFile('srf_ime_setup.exe');
    HelperExe := ExpandConstant('{tmp}\srf_ime_setup.exe');
    repeat
      Result := PrepareUpgradeFiles(AppDir, HelperExe);
      if (Result = '') or WizardSilent then break;
      Log(Result);
    until MsgBox(Result, mbInformation, MB_RETRYCANCEL) <> IDRETRY;
  except
    Result := '无法准备升级：' + GetExceptionMessage;
  end;
  if Result <> '' then SetInstallMaintenance(False);
end;

function RunSetupHelper(const Params, Status: string; AsOriginalUser: Boolean): Integer;
var
  Launched: Boolean;
  SetupExe, AppDir, WarningText: string;
begin
  WizardForm.StatusLabel.Caption := Status;
  WizardForm.FilenameLabel.Caption := '';
  WizardForm.StatusLabel.Update;
  AppDir := ExpandConstant('{app}');
  SetupExe := AddBackslash(AppDir) + 'srf_ime_setup.exe';
  if AsOriginalUser then begin
    Launched := ExecAsOriginalUser(SetupExe, Params, AppDir, SW_HIDE, ewWaitUntilTerminated, Result);
    if not Launched then begin
      Log('ExecAsOriginalUser failed (' + SysErrorMessage(Result) + '); falling back to Exec.');
      Launched := Exec(SetupExe, Params, AppDir, SW_HIDE, ewWaitUntilTerminated, Result);
    end;
  end else
    Launched := Exec(SetupExe, Params, AppDir, SW_HIDE, ewWaitUntilTerminated, Result);
  if not Launched then
    RaiseException(Status + #13#10 + SysErrorMessage(Result));
  if (Result = 11) and (Pos('--report-setup-status', Params) > 0) then begin
    WaitingForLogin := True;
    exit;
  end;
  if (Result = 10) and (Pos('--report-setup-status', Params) > 0) then begin
    SetupHealthCheckFailed := True;
    Log('Setup health check failed with exit code 10. Status=' + Status);
    if not WizardSilent then begin
#if KXMachineInstall
      WarningText :=
        '输入法文件与系统服务已部署，但当前用户的输入法启用或引擎自检未通过（退出码 10）。' + #13#10 + #13#10 +
        '可能原因：当前桌面用户的语言列表未生效或引擎初始化异常。' + #13#10 +
        '日志路径：' + ExpandConstant('{localappdata}\kaixin\install_user.log') + #13#10 + #13#10 +
        '请查看日志，或从开始菜单运行「修复开心输入法」。';
#else
      WarningText :=
        '输入法注册或环境自检未通过（退出码 10），开心输入法可能无法在系统语言栏中显示。' + #13#10 + #13#10 +
        '提示：在全新 Windows 系统上，用户版安装程序无法单独完成系统级 TSF 注册；请先运行一次管理员版安装程序（kaixin-setup-*.exe）完成系统级注册。' + #13#10 +
        '日志路径：' + ExpandConstant('{localappdata}\kaixin\install_user.log') + #13#10 + #13#10 +
        '如需排查，也可从开始菜单运行「修复开心输入法」并查看上述日志。';
#endif
      MsgBox(WarningText, mbError, MB_OK);
    end;
    exit;
  end;
  if Result <> 0 then
    RaiseException(Status + #13#10 + '退出码 ' + IntToStr(Result) + #13#10 +
      '请查看安装目录的 install_machine.log 或桌面用户 %LOCALAPPDATA%\kaixin\install_user.log。');
end;

procedure LayoutFinishedPage(const Summary: string);
var
  RunListHeight: Integer;
  RunListTop: Integer;
  AvailableLabelHeight: Integer;
begin
  WizardForm.FinishedLabel.Caption := Summary;
  if WizardForm.RunList.Visible then begin
    RunListHeight := ScaleY(28);
    WizardForm.FinishedLabel.AdjustHeight;
    RunListTop := WizardForm.FinishedLabel.Top + WizardForm.FinishedLabel.Height + ScaleY(8);
    if RunListTop + RunListHeight > WizardForm.FinishedPage.Height - ScaleY(8) then begin
      RunListTop := WizardForm.FinishedPage.Height - RunListHeight - ScaleY(8);
      AvailableLabelHeight := RunListTop - WizardForm.FinishedLabel.Top - ScaleY(8);
      if AvailableLabelHeight > 0 then
        WizardForm.FinishedLabel.Height := AvailableLabelHeight;
    end;
    WizardForm.RunList.Top := RunListTop;
    WizardForm.RunList.Height := RunListHeight;
  end;
end;
