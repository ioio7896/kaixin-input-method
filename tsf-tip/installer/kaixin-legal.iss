[Setup]
AppPublisherURL=https://github.com/ioio7896/kaixin-input-method
AppSupportURL=https://github.com/ioio7896/kaixin-input-method
LicenseFile=安装与使用条款.txt
DisableWelcomePage=no
WizardImageFile=..\..\assets\installer-welcome.bmp
WizardSmallImageFile=..\..\assets\installer-mark.bmp
WizardImageStretch=yes

[Messages]
WelcomeLabel1=欢迎安装开心输入法
#if KXIncludeOcr == "1"
WelcomeLabel2=此版本包含输入法和离线 OCR 组件，可从截图中提取文字。%n%n安装完成后，按 Win + 空格切换输入法。打开设置中的「外观」，可调整候选栏、字体和主题。
#else
WelcomeLabel2=此版本包含输入法，不含 OCR 文字识别组件。%n%n安装完成后，按 Win + 空格切换输入法。打开设置中的「外观」，可调整候选栏、字体和主题。
#endif
FinishedHeadingLabel=开心输入法安装完成
WizardLicense=开心输入法安装与使用条款
ConfirmUninstall=卸载 %1 将清除当前 Windows 用户在本机的输入法配置、学习词库、剪贴板历史、OCR 历史、缓存和日志，并恢复微软拼音。%n%n请先备份需要保留的数据。保存在上述数据目录以外的截图和导出文件会保留在原位置。%n%n确定继续卸载吗？

[Files]
Source: "安装与使用条款.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "隐私说明.txt"; DestDir: "{app}"; Flags: ignoreversion
