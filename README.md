<p align="center">
  <img src="assets/kaixin-input-icon.png" width="96" alt="开心输入法图标">
</p>

<h1 align="center">开心输入法</h1>

<p align="center"><strong>让输入法，回归输入本身。</strong></p>
<p align="center">免费开源 · 无广告 · 无需登录 · 离线打字</p>

<p align="center">
  <a href="https://github.com/ioio7896/kaixin-input-method/releases/latest"><strong>下载 Windows 版</strong></a> ·
  <a href="#选哪个安装包">安装包选择</a> ·
  <a href="docs/guide.md">使用指南</a> ·
  <a href="CHANGELOG.md">更新日志</a>
</p>

## 还记得输入法只是输入法的时候吗？

装好就能打字，不用先注册账号，也不用翻遍设置去关广告。写邮件时，常用的名字可以越打越顺手。出差断了网，照样能打拼音、写生字、从截图里提取文字。

开心输入法把拼音解析、候选排序和个人词库都放在你的电脑上。你可以置顶常用词、移除不想保留的词条，也可以关闭学习。

## 试试少敲几个键

| 想输入 | 试着敲 | 用到的功能 |
| --- | --- | --- |
| 输入法 | `shrf` | 声母简拼，保留完整的 `sh` |
| 你什么时候回来 | `nsmshhl` | 一串首字母，直接组句 |
| 明天的日期 | `vv rq mingtian` | 写通知时直接插入日期 |
| 255 的十六进制写法 | `vv hex 255` | 在输入框里做进制转换 |

想试更多用法？看看 [VV 直输助手](docs/guide.md#vv-直输助手)。

## 按你的习惯打字

**打快了，偶尔按错键。** 相邻键按反了，或词尾漏了一个字母，可以让输入法帮忙纠错。在「设置 → 输入 → 拼写与纠错」里，用同一句话比较关闭、轻度、标准和强力四档候选。试输入不会写进个人词库。

**玩游戏时，把按键留给游戏。** 在支持识别聊天框的游戏里，打开聊天栏就能打中文，退出聊天后按键交还游戏。遇到识别不了的自绘聊天框，也可以用快捷键手动切换。[游戏聊天设置](docs/guide.md#游戏键盘直通与中文聊天)

**遇到不会读的字。** 可以直接手写。字在图片或扫描件里？装上 OCR 版，框选屏幕上的文字就能在本机识别、复制。[截图与识字](docs/guide.md#ocr-与截图)

**想换个候选窗。** 在「外观」中选择日常、长句或办公场景，点击「试用 10 秒」，看看真实的候选窗放在常用软件里是否顺眼。试用不会保存其他修改。[皮肤与主题](docs/guide.md#主题)

## 选哪个安装包

当前版本为 **2026.1226.1318**，支持 64 位 Windows 10 和 Windows 11。

前往 [GitHub Releases](https://github.com/ioio7896/kaixin-input-method/releases/latest)，在附件（Assets）里选一个安装包即可。

| 安装包文件名开头 | 适合你，如果你想…… |
| --- | --- |
| **`kaixin-setup-ime`** | 用拼音、手写和常用工具，省去 OCR 模型的下载 |
| **`kaixin-setup-ocr`** | 在上述功能之外，还能离线提取图片中的文字 |

安装后按 `Win + 空格` 切到开心输入法。输入拼音后按空格选首项，按数字键选其他候选，轻按 `Shift` 切换中英文。

> 升级会保留个人词库和设置。**卸载会清除当前用户的本地数据**，包括学习词库和剪贴板历史。请先备份需要保留的内容。[安装、升级与卸载](docs/guide.md#安装)

## 你的数据去了哪里？

- **打字和识字**都在本机完成。拼音核心不会上传输入内容，本地 OCR 不会上传识别图片。
- **剪贴板后台采集默认关闭。** 主动打开剪贴板管理器、刷新或使用 `vvu` 时，会读取一次当前文本。全局隐私模式也会阻止这些读取。[查看本地数据与隐私设置](docs/guide.md#隐私与安全)
- **翻译需要另装软件。** 可联动 [HY2 翻译](https://github.com/ioio7896/hy2-translator) 或 WinTranslator。选中的内容会交给翻译软件处理，是否联网取决于该软件。[配置翻译](docs/guide.md#hy-mt2-翻译机联动)

## 深入了解

- **使用与设置** · [完整指南](docs/guide.md) · [配置项](docs/config_reference.md) · [皮肤制作](docs/skin_theme_schema.md)
- **开发与验证** · [从源码构建](docs/guide.md#从源码构建) · [运行验证](docs/guide.md#验证) · [词库来源](data_sources/README.md)
- **参与项目** · [反馈问题](https://github.com/ioio7896/kaixin-input-method/issues) · [贡献指南](CONTRIBUTING.md) · [私下报告安全问题](SECURITY.md)

开心输入法由 [ioio7896](https://github.com/ioio7896) 发起。自研代码和文档采用 [Apache License 2.0](LICENSE)。再分发前请阅读[署名与品牌要求](docs/guide.md#许可证与再分发规则)、[许可范围](LICENSE_SCOPE.md)和[第三方声明](THIRD_PARTY_NOTICES.md)。
