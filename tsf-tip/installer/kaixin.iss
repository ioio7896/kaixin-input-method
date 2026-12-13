#ifndef KXAppVersion
#error The release build must pass /DKXAppVersion=<version>
#endif
#ifndef KXPackageDir
#define KXPackageDir "..\..\dist\kaixin-package"
#endif
#ifndef KXOutputBaseFilename
#define KXOutputBaseFilename "kaixin-setup"
#endif
#ifndef KXIncludeTranslation
#define KXIncludeTranslation "0"
#endif
#ifndef KXIncludeOcr
#define KXIncludeOcr "1"
#endif
#ifndef KXComponentRapidOcrPayload
#define KXComponentRapidOcrPayload ""
#endif
#define KXMachineInstall 1
#define KXBaseAppName "开心输入法"
#if KXIncludeOcr == "1"
#define KXAppName "开心输入法 + OCR"
#else
#define KXAppName "开心输入法"
#endif

[Setup]
AppId={{2B91F956-7D55-4D85-B3A6-456A4A5DBB84}
AppName={#KXBaseAppName}
AppVerName={#KXAppName} {#KXAppVersion}
AppVersion={#KXAppVersion}
VersionInfoVersion={#KXAppVersion}.0
VersionInfoTextVersion={#KXAppVersion}
AppPublisher={#KXBaseAppName}
UninstallDisplayName={#KXBaseAppName}
VersionInfoDescription={#KXAppName} 安装程序
SetupIconFile=..\..\assets\kaixin-input.ico
DefaultDirName={code:PreferredInstallDir}
DefaultGroupName={#KXBaseAppName}
DisableDirPage=yes
UsePreviousAppDir=no
DisableProgramGroupPage=yes
OutputDir=..\..\dist
OutputBaseFilename={#KXOutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
PrivilegesRequired=admin
WizardStyle=modern
AlwaysRestart=no
CloseApplications=no
RestartApplications=no
RestartIfNeededByRun=no

#include "kaixin-legal.iss"

[Languages]
Name: "chinesesimp"; MessagesFile: "ChineseSimplified.isl"

[Files]
#include "kaixin-payload.iss"

[InstallDelete]
Type: files; Name: "{group}\开心输入法 OCR.lnk"; Check: not OcrIncluded
Type: filesandordirs; Name: "{app}\RapidOCRLite"; Check: not OcrIncluded

[UninstallDelete]
Type: files; Name: "{app}\current_runtime_payload.txt"
Type: files; Name: "{app}\install_machine.log"
Type: files; Name: "{app}\tip_registration.log"
Type: files; Name: "{app}\tip_registration_user.log"

[Registry]
Root: HKLM; Subkey: "SOFTWARE\Microsoft\Active Setup\Installed Components\{{E6A8F4D2-3B19-4C7A-9E51-82D4A6F1C90B}"; ValueType: string; ValueName: ""; ValueData: "{#KXBaseAppName}"; Flags: uninsdeletekey
Root: HKLM; Subkey: "SOFTWARE\Microsoft\Active Setup\Installed Components\{{E6A8F4D2-3B19-4C7A-9E51-82D4A6F1C90B}"; ValueType: dword; ValueName: "IsInstalled"; ValueData: "1"; Flags: uninsdeletekey
Root: HKLM; Subkey: "SOFTWARE\Microsoft\Active Setup\Installed Components\{{E6A8F4D2-3B19-4C7A-9E51-82D4A6F1C90B}"; ValueType: string; ValueName: "StubPath"; ValueData: """{app}\srf_ime_setup.exe"" install-user --use-machine-registration --root ""{app}"" --skip-verify --skip-acl --skip-runtime-cleanup"; Flags: uninsdeletekey
Root: HKLM; Subkey: "SOFTWARE\Microsoft\Active Setup\Installed Components\{{E6A8F4D2-3B19-4C7A-9E51-82D4A6F1C90B}"; ValueType: string; ValueName: "Version"; ValueData: "{code:ActiveSetupVersion}"; Flags: uninsdeletekey

[Icons]
Name: "{group}\开心输入法设置"; Filename: "{app}\srf_ime_desktop.exe"; Parameters: "--tool=settings"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\开心输入法剪贴板"; Filename: "{app}\srf_ime_desktop.exe"; Parameters: "--tool=clipboard"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\开心输入法手写查字"; Filename: "{app}\srf_ime_desktop.exe"; Parameters: "--tool=handwrite"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\开心输入法符号大全"; Filename: "{app}\srf_ime_desktop.exe"; Parameters: "--tool=symbols"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\开心输入法屏幕键盘"; Filename: "{app}\srf_ime_desktop.exe"; Parameters: "--tool=keyboard"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\开心输入法 OCR"; Filename: "{app}\srf_ime_desktop.exe"; Parameters: "--tool=ocr"; IconFilename: "{app}\assets\kaixin-input.ico"; Check: OcrIncluded
Name: "{group}\修复开心输入法"; Filename: "{app}\srf_ime_setup.exe"; Parameters: "repair --root ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\开心输入法日志"; Filename: "{win}\explorer.exe"; Parameters: """{localappdata}\kaixin"""; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\导出开心输入法诊断包"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\export_diagnostics.ps1"" -InstallationRoot ""{app}"""; WorkingDir: "{app}"; IconFilename: "{app}\assets\kaixin-input.ico"
Name: "{group}\卸载开心输入法"; Filename: "{uninstallexe}"; IconFilename: "{app}\assets\kaixin-input.ico"

[Run]
Filename: "{code:NativePowerShell}"; Parameters: "{code:GetStaleHostsParams}"; Description: "查看仍在使用旧版的应用"; Flags: postinstall unchecked skipifsilent runhidden runasoriginaluser nowait; Check: OfferStaleHosts

[Code]
const
  KaixinStateRegKey = 'Software\kaixin\State';
  KaixinInstallMaintenanceValue = 'InstallMaintenance';
  KaixinInstallMaintenanceTickValue = 'InstallMaintenanceTick';

var
  CurrentUserHealthy: Boolean;
  RestartPage: Integer;
  RestartChoice: TNewCheckBox;
  DeferredFinish: Boolean;

#include "kaixin-common-code.iss"

function OcrIncluded(): Boolean;
begin
  Result := '{#KXIncludeOcr}' = '1';
end;

function ShouldInstallRapidOcrPayload(const RelativeName: string): Boolean;
begin
  InitializeComponentChecks();
  Result := OcrIncluded() and InstallRapidOcrPayloadComponent and ShouldCopyFile(RelativeName);
end;

function InitializeSetup(): Boolean;
begin
  Result := InitializeSetupShared();
end;

procedure DeinitializeSetup();
begin
  SetInstallMaintenance(False);
end;

function GetInstallMachineParams(): string;
var
  AppDir: string;
begin
  AppDir := ExpandConstant('{app}');
  Result := 'install-machine --root "' + AppDir + '" --staged-runtime --verify-core-only';
end;

function GetInstallUserParams(): string;
var
  AppDir: string;
begin
  AppDir := ExpandConstant('{app}');
  Result := 'install-user --root "' + AppDir + '" --use-machine-registration --report-setup-status ' +
    '--skip-verify --skip-acl --skip-runtime-cleanup';
end;

procedure ShowRestartChoice(Page: Integer; YesOption, NoOption: TNewRadioButton);
var
  I: Integer;
begin
  RestartPage := Page;
  NoOption.Checked := True;
  YesOption.Visible := False;
  NoOption.Visible := False;
  if WizardSilent then exit;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/NORESTART') = 0 then exit;
  if RestartChoice = nil then RestartChoice := TNewCheckBox.Create(WizardForm);
  RestartChoice.Parent := YesOption.Parent;
  RestartChoice.SetBounds(YesOption.Left, YesOption.Top, YesOption.Width, YesOption.Height);
  RestartChoice.Checked := False;
  RestartChoice.Caption := '点击「完成」后立即重启电脑';
  RestartChoice.Visible := True;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if RestartChoice <> nil then RestartChoice.Visible := False;
  RestartPage := 0;
  if (CurPageID = wpPreparing) and WizardForm.PreparingYesRadio.Visible and
      not WizardForm.PreparingMemo.Visible then begin
    WizardForm.PreparingLabel.Caption := 'Windows 正在等待重启，以完成上次安装留下的文件操作。' + #13#10 + #13#10 +
      '请保存工作，重启后重新打开本安装包。';
    ShowRestartChoice(CurPageID, WizardForm.PreparingYesRadio, WizardForm.PreparingNoRadio);
  end else if CurPageID = wpFinished then begin
    if WizardForm.YesRadio.Visible then begin
      WizardForm.FinishedLabel.Caption := 'Windows 需要重启以完成待处理的安装操作。请先保存工作。';
      ShowRestartChoice(CurPageID, WizardForm.YesRadio, WizardForm.NoRadio);
    end else
      LayoutFinishedPage(BuildFinishedSummary());
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Selected: Boolean;
begin
  Result := True;
  if (RestartPage = 0) or (CurPageID <> RestartPage) then exit;
  if WizardSilent then begin
    { Inno's very-silent Finish ignores the radio buttons and restarts
      unconditionally. A blocked pre-install click aborts the silent run. }
    Result := False;
    Log('Restart deferred by unattended setup.');
    if CurPageID = wpFinished then begin
      DeferredFinish := True;
      FinishScopeUpgrade();
      { End the message loop just as Setup's own TerminateApp does. This lets
        DeinitializeSetup and temporary-file cleanup run without calling Finish. }
      PostMessage(0, $0012, 0, 0);
    end;
    exit;
  end;
  Selected := False;
  if RestartChoice <> nil then Selected := RestartChoice.Visible and RestartChoice.Checked;
  if CurPageID = wpPreparing then
    WizardForm.PreparingYesRadio.Checked := Selected
  else
    WizardForm.YesRadio.Checked := Selected;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssDone then FinishScopeUpgrade();
  if CurStep = ssPostInstall then begin
    RunSetupHelper(GetInstallMachineParams(), '正在校验核心文件并注册 64 位和 32 位输入服务…', False);
    SetInstallMaintenance(False);
    try
      CurrentUserHealthy := RunSetupHelper(GetInstallUserParams(), '正在为桌面用户启用输入法并检查引擎…', True) = 0;
    except
      RunSetupHelper('rollback-machine --root "' + ExpandConstant('{app}') + '"', '正在恢复旧版输入法注册…', False);
      RaiseException(GetExceptionMessage());
    end;
    if SetupHealthCheckFailed then
      RunSetupHelper('rollback-machine --root "' + ExpandConstant('{app}') + '"', '正在恢复旧版输入法注册…', False)
    else if CurrentUserHealthy or WaitingForLogin then
      RunSetupHelper('finish-machine --root "' + ExpandConstant('{app}') + '"', '正在清理已退出应用的旧版文件…', False);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    RemoveCurrentUserData();
end;

procedure DeinitializeUninstall();
begin
  if (not UninstallSilent) and DirExists(ExpandConstant('{app}\runtime')) then
    MsgBox('部分运行时文件可能仍被系统或应用占用，将在相关程序退出或下次重启后自动清理。', mbInformation, MB_OK);
end;

[UninstallRun]
Filename: "{app}\srf_ime_setup.exe"; Parameters: "uninstall-machine --root ""{app}"" --skip-file-removal --skip-current-user-cleanup"; Flags: runhidden waituntilterminated; RunOnceId: "KaixinInputUnregisterMachine"
