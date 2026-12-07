#ifndef KXAppVersion
#error The release build must pass /DKXAppVersion=<version>
#endif
#ifndef KXPackageDir
#define KXPackageDir "..\..\dist\kaixin-package"
#endif
#ifndef KXOutputBaseFilename
#define KXOutputBaseFilename "kaixin-user-setup"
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
#define KXMachineInstall 0
#define KXBaseAppName "开心输入法"
#if KXIncludeOcr == "1"
#define KXAppName "开心输入法 + OCR"
#else
#define KXAppName "开心输入法"
#endif

[Setup]
AppId={{2B91F956-7D55-4D85-B3A6-456A4A5DBB84}-User
AppName={#KXBaseAppName}
AppVerName={#KXAppName} {#KXAppVersion}
AppVersion={#KXAppVersion}
VersionInfoVersion={#KXAppVersion}.0
VersionInfoTextVersion={#KXAppVersion}
AppPublisher={#KXBaseAppName}
UninstallDisplayName={#KXBaseAppName}
VersionInfoDescription={#KXAppName} 安装程序
SetupIconFile=..\..\assets\kaixin-input.ico
DefaultDirName={localappdata}\Programs\kaixin
DefaultGroupName={#KXBaseAppName}
DisableDirPage=yes
UsePreviousAppDir=no
DisableProgramGroupPage=yes
OutputDir=..\..\dist
OutputBaseFilename={#KXOutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64os
PrivilegesRequired=lowest
WizardStyle=modern
AlwaysRestart=no
CloseApplications=no
RestartApplications=no
RestartIfNeededByRun=no

#include "kaixin-legal.iss"

[Languages]
Name: "chinesesimp"; MessagesFile: "ChineseSimplified.isl"

[Files]
Source: "{#KXPackageDir}\srf_ime_setup.exe"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "{#KXPackageDir}\*"; DestDir: "{app}"; Excludes: "srf_ime_setup.exe,runtime\*,RapidOCRLite\*,models\*,component_manifest.ini"; Flags: ignoreversion recursesubdirs createallsubdirs restartreplace uninsrestartdelete solidbreak
Source: "{#KXPackageDir}\runtime\*"; DestDir: "{app}\runtime"; Flags: ignoreversion restartreplace recursesubdirs createallsubdirs uninsrestartdelete solidbreak
Source: "{#KXPackageDir}\RapidOCRLite\*"; DestDir: "{app}\RapidOCRLite"; Flags: ignoreversion recursesubdirs createallsubdirs restartreplace uninsrestartdelete skipifsourcedoesntexist solidbreak; Check: ShouldInstallRapidOcrPayload
Source: "{#KXPackageDir}\component_manifest.ini"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete solidbreak

[InstallDelete]
Type: filesandordirs; Name: "{app}\RapidOCRLite"; Check: ShouldInstallRapidOcrPayload
Type: files; Name: "{group}\开心输入法 OCR.lnk"; Check: not OcrIncluded
Type: filesandordirs; Name: "{app}\RapidOCRLite"; Check: not OcrIncluded

[UninstallDelete]
Type: files; Name: "{app}\install_machine.log"
Type: files; Name: "{app}\tip_registration.log"
Type: files; Name: "{app}\tip_registration_user.log"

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
Filename: "{sys}\shutdown.exe"; Parameters: "/r /t 0"; Description: "安装完成后立即重启电脑"; Flags: postinstall unchecked skipifsilent runhidden nowait

[Code]
const
  KaixinStateRegKey = 'Software\kaixin\State';
  KaixinInstallMaintenanceValue = 'InstallMaintenance';
  KaixinInstallMaintenanceTickValue = 'InstallMaintenanceTick';

var
  CurrentUserHealthy: Boolean;

#include "kaixin-common-code.iss"

function TranslationIncluded(): Boolean;
begin
  Result := '{#KXIncludeTranslation}' = '1';
end;

function OcrIncluded(): Boolean;
begin
  Result := '{#KXIncludeOcr}' = '1';
end;

function ShouldInstallRapidOcrPayload(): Boolean;
begin
  InitializeComponentChecks();
  Result := OcrIncluded() and InstallRapidOcrPayloadComponent;
end;

function StatusText(const Ok: Boolean): string;
begin
  if Ok then
    Result := '成功'
  else
    Result := '请查看日志';
end;

function BuildFinishedSummary(): string;
var
  UserLog: string;
  UserOk: Boolean;
  TrayOk: Boolean;
  Headline: string;
begin
  UserLog := ExpandConstant('{localappdata}\kaixin\install_user.log');
  UserOk := CurrentUserHealthy and (not SetupHealthCheckFailed) and
    CurrentInstallLogContains(UserLog, 'event=install_health_check status=ok');
  TrayOk := CurrentInstallLogContains(UserLog, 'OK: started tray helper');

  if SetupHealthCheckFailed or (not UserOk) then
    Headline := '{#KXAppName} 未完成输入法注册或环境自检失败，需要进一步处理。'
  else
    Headline := '{#KXAppName} 已安装完成。';

  Result :=
    Headline + #13#10 + #13#10 +
    'TSF 注册：' + StatusText(UserOk) + #13#10 +
    '输入法列表：' + StatusText(UserOk) + #13#10 +
    '托盘启动：' + StatusText(TrayOk) + #13#10;
  if OcrIncluded() then
    Result := Result + 'OCR 扩展：已安装' + #13#10
  else
    Result := Result + 'OCR 扩展：未安装' + #13#10;
  if TranslationIncluded() then
    Result := Result + '外部翻译联动：已启用（需另行安装 HY-MT2 翻译机或 WinTranslator）' + #13#10
  else
    Result := Result + '外部翻译联动：未启用' + #13#10;
  Result := Result + #13#10 +
    '日志目录：' + ExpandConstant('{localappdata}\kaixin') + #13#10;
  if SetupHealthCheckFailed or (not UserOk) then
    Result := Result + '提示：全新 Windows 系统需要运行一次管理员版安装程序（kaixin-setup-*.exe）完成系统级 TSF 注册，或查看日志排查。'
  else
    Result := Result + '按 Win + 空格选择开心输入法。升级后，已打开的软件可在重新打开后使用新版。';
end;

function InitializeSetup(): Boolean;
begin
  Result := InitializeSetupShared();
end;

function GetInstallUserParams(): string;
var
  AppDir: string;
begin
  AppDir := ExpandConstant('{app}');
  Result := 'install-user --root "' + AppDir + '" --verify-core-only --report-setup-status --skip-runtime-cleanup';
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpFinished) and not WizardForm.YesRadio.Visible then
    LayoutFinishedPage(BuildFinishedSummary());
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then begin
    SetInstallMaintenance(False);
    CurrentUserHealthy := (RunSetupHelper(GetInstallUserParams(), '正在校验核心文件、注册输入法并刷新语言栏…', False) = 0) and (not SetupHealthCheckFailed);
  end;
end;

procedure DeinitializeSetup();
begin
  SetInstallMaintenance(False);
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
