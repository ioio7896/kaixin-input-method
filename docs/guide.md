# 开心输入法使用与开发指南

[返回项目首页](../README.md)

开心输入法是一款面向 Windows 的本地中文输入法。C++/Win32 前端通过 Windows
TSF（Text Services Framework）接入系统输入法，Rust 进程负责拼音解析、候选排序、
用户学习和辅助工具。

可选联动 · [HY2 翻译](https://github.com/ioio7896/hy2-translator) 支持候选词、整句、选区和 OCR 本地翻译。两个项目均可独立使用。[查看配置方法](https://github.com/ioio7896/hy2-translator/blob/main/docs/KAIXIN_IME.md)

项目强调三个方向：

- **本地优先**：拼音计算、词库、手写和 OCR 均在本机运行。
- **行为可控**：学习、剪贴板采集、功能热键、应用排除和诊断级别均可配置。
- **可验证**：词库来源、构建流程、候选质量、IPC 和候选窗均有检查。

目标平台为 64 位 Windows；安装包同时包含 64 位和 32 位
TSF/辅助组件，以适配不同位数的宿主程序。

当前支持 Windows 10 和 Windows 11。Windows Server、Windows on ARM、Wine
以及早于 Windows 10 的版本不在正式支持范围内。

> [!IMPORTANT]
> 拼音核心和本地 OCR 不会上传输入内容。翻译功能通过另行安装的 HY-MT2 翻译机或 WinTranslator
> 完成，是否联网及其数据处理方式由外部翻译软件自身决定（HY-MT2 翻译机使用本地模型）；本仓库不打包翻译模型
> 或翻译运行时。

## 功能概览

### 拼音输入

在设置的「输入 → 拼写与纠错」中可选择关闭、轻度、标准或强力纠错。输入拼音或点选示例即可比较各档候选，试输入不会写入个人学习记录。设置搜索支持中文、拼音和首字母。可在「外观」中预览日常、长句、办公三种场景，点击「试用 10 秒」查看真实候选窗，试用不会保存其他修改。

- 2026-10-07：同步安卓扩充的 78 个分类词库，为 Windows 新增 38,491 个词语/读音。覆盖购物物流、办公政务、社保法律、医疗育儿、教育出行、数码软件、制造能源、成语和长短语等。新增分类默认开启，可在词库设置中按中文名称独立开关；低频语料保留低权重。来源及各分类数量见 [分类扩充说明](../lexicon/windows-category-import-notice.md)。

- 全拼、简拼和全拼/声母混拼。支持完整声母简拼（如 `shrf` 输入“输入法”）、连续简拼组句（如 `nsmshhl` 输入“你什么时候回来”）以及标注“续选”的分段输入。
- 根据前文和当前应用的近期选词调整排序。应用偏好仅在引擎运行期间保留。反复输入的常用短语可形成个人简拼别名，详见[候选词与学习说明](candidate-word-stability.md)。
- 整句、长词、短词和单字候选联合排序。
- 字符 Bigram、词频、用户频次、上下文和近期选择信号。
- 邻键、漏键、调序和近音等输入纠错。
- `z/zh`、`c/ch`、`s/sh`、`n/l`、`f/h`、`an/ang`、`en/eng`、
  `in/ing` 等可选模糊音。
- 内置双拼方案、简繁输出和自定义短语。
- 英文词候选、日期时间直输、符号和 Emoji。
- 用户词条学习、置顶、移除、导入、明文导出和清空。

### 候选窗口与兼容性

- 竖排或横排，每页 3～9 项。
- 经典、紧凑、卡片布局及多种密度。
- 字体、字号、字重、透明度、浅色、深色、高对比度和材质设置。
- 鼠标提交、滚轮翻页、增强定位和候选来源/读音调试信息。
- 全屏及游戏应用候选覆盖层。
- 按应用设置候选策略、覆盖层位置、缩放、显示器和提交方式。
- TSF、Unicode SendInput、剪贴板粘贴等提交兼容方案。

### 本地工具

- **剪贴板管理器**：搜索、置顶、复制、粘贴、快粘和清空文本历史。
- **手写查字**：独立画布、候选复制和直接粘贴。
- **符号大全**：托盘菜单打开置顶的 10×10 符号软键盘，支持分类、全局搜索、最近使用、直接输入和仅复制。
- **截图**：原生 Windows Graphics Capture，支持智能框选、自由区域和当前窗口截图。
- **OCR**：本地 RapidOCRLite（PP-OCRv6），支持预处理、二次框选、历史和结果整理。
- **翻译联动**：候选词、整句、选区和 OCR 共用输入法预览窗口；外部 HY-MT2 翻译机或 WinTranslator 通过当前用户命名管道完成翻译并回传结果。预览支持原译文对照、确认输入、复制及取消。
- **托盘与设置**：统一管理输入、外观、工具、应用兼容和隐私选项。

## 架构

```text
Windows 应用 / TSF 宿主
        │
        ▼
tsf-tip/srf_tsf_tip.dll       C++：按键、composition、候选窗、应用兼容
        │  本地命名管道 + capability
        ▼
srf_ime_engine.exe            Rust：解析、候选、学习、词库和剪贴板查询
        │
        ├── srf_ime_desktop.exe    托盘、设置、剪贴板、手写、符号、软键盘、OCR
        └── 翻译请求（候选词 / 托盘 / OCR） ──► 外部 HY-MT2 / WinTranslator
```

候选窗口通常由 TSF 进程内渲染；全屏或无 UI 宿主可按策略切换到独立的
`srf_ime_overlay.exe`。

交互引擎优先使用热词索引。精确全拼的热词候选少于 3 项时，会查询随安装包生成的
`lexicon/cold_lexicon.sqlite`，每次最多召回 16 项，SQLite 页缓存限额为 512 KiB，
另保留最近 64 个查询结果。该索引沿用构建选择的 standard/full 词库范围，不做前缀、
简拼或纠错扫描；自定义可选词库配置时停用默认冷词索引，避免绕过词库开关。
旧安装目录缺少该文件时仍可使用热词输入，重新完整构建安装包后可获得冷词召回。

性能诊断中，`srf_ipc_lookup` 区分排队、锁等待、初始化、引擎计算和序列化耗时；
`srf_ipc_lookup_write` 记录服务端响应写入耗时，以 session/request ID 对应查询。
候选绘制耗时继续使用 TSF 的 `CandidateWindow/Paint` 记录。响应写入耗时不等于完整
往返延迟，也不包含绘制时间。verbose 级别新增 `srf_candidate_stage`，记录阶段名称、
候选数量和首屏位置变化，新增字段不记录输入或候选正文。

Rust 工作区由 kaixin-core 调度查词、排序和学习。kaixin-pinyin 提供分词、词表和语言模型，
kaixin-platform 提供 Windows IPC 和本地存储支撑。截图、翻译和剪贴板分别由
kaixin-capture、kaixin-translate 和 kaixin-clipboard 管理。桌面宿主通过 --tool 参数选择工具。
引擎候选响应采用协议 v6 的变长二进制帧，仅传输每条候选实际包含的字段。

语言模型、单字读音、简繁映射和符号目录存放在安装目录的 `model-data` 中。运行时通过
SHA-256 清单选择并只读映射数据。二元语言模型直接在映射上查分。开发时可运行
`cargo run --release -p kaixin-pinyin --bin bake_model` 重新生成数据，默认写入
`pinyin-ime/target/model-data`。应用在进程启动后使用同一份数据快照，更新数据后重启相应进程即可加载。

## 安装

从 [GitHub Releases](https://github.com/ioio7896/kaixin-input-method/releases/latest) 下载一个安装包即可。需要本地截图识字时选 `kaixin-setup-ocr`，仅需输入法时选 `kaixin-setup-ime`。

```text
kaixin-setup-ime-<version>-<timestamp>.exe
kaixin-setup-ocr-<version>-<timestamp>.exe
```

运行安装包并允许管理员权限请求。安装成功后按 `Win + 空格` 选择“开心输入法”。
旧管理员版和旧用户版均可直接运行此包升级，个人词库和设置会保留。安装程序会自动刷新输入服务。
升级后，如果检测到当前会话中仍在使用旧版输入法的应用，完成页会提示应用名称。
保存工作后重新打开提示的应用即可使用新版，安装程序不会主动关闭这些应用。
只有 Windows 要求重启才能完成待处理的安装操作时，安装向导才会显示重启选项，默认不勾选。
静默安装或使用 `/NORESTART` 时不会自动重启。
若提示旧引擎尚未保存学习词，请从托盘退出开心输入法后重试。

安装向导会显示《开心输入法安装与使用条款》，选择同意后才能继续。安装目录中可再次查阅条款、隐私说明及第三方声明。
无人值守部署请先阅读协议并在静默安装时传入 `/ACCEPTTERMS=1`。交互式卸载在清理前提示备份并请求确认；静默卸载须显式传入 `/CONFIRMDATAREMOVAL=1` 确认清除数据。

普通卸载和静默卸载都会删除当前 Windows 用户的开心输入法数据，包括配置、学习词库、
剪贴板历史、OCR 历史、缓存和日志，并将默认输入法恢复为微软拼音。自行保存到其他目录
的截图和导出的文件可在原路径找到。

## 基本使用

- 输入 nsmshhl 可尝试连续简拼“你什么时候回来”。拼音中可以混用全拼和首字母。
- 打开“按应用记住中英文”后，按程序名在本机记住切换结果。此选项默认关闭，显式应用规则优先。开启全局中英文同步后，按应用记忆暂停。不同目录下的同名程序会共用状态。
- 选词后 3 秒内按 Ctrl+Shift+Backspace，可将刚上屏的候选恢复为待编辑拼音。如果焦点、光标或原文已变化，或应用不支持核对文本位置，就放弃撤销。设置中可以关闭此快捷键。
- 自定义短语可从文本文件合并到编辑区。重复项自动去重，格式错误时保留原内容。检查后保存设置。导出文件是明文，请妥善保管。

### 个人词库与统计

个人词库有变更并落盘时会定期检查备份，首次创建后距上次备份至少 24 小时才再次自动保存。可在词库页手动备份，最多保留 3 份。恢复时先保存当前内容。备份依赖本机 Windows 账户，在其他电脑或账户上可能无法读取。清空个人词库时会一起清除备份。

词库页的输入统计来自当前引擎进程中已处理的学习提交，计数器不记录原文。未触发学习的输入不计入，可手动清零，重启引擎后重新计数。

| 操作 | 默认按键 |
| --- | --- |
| 输入拼音 | `a-z` |
| 选择候选 | `1-9` |
| 提交首选 | `Space` / `Enter` |
| 取消 composition | `Esc` |
| 删除输入 | `Backspace` |
| 翻页 | `-` / `=`、`,` / `.`、`PageUp` / `PageDown` |
| 轻按切换中英文 | `Shift` |

截图、剪贴板、设置、手写、OCR 和翻译等全局功能热键**默认关闭**，请在设置页按需
启用，避免与其他程序冲突。

### 翻译预览

- 输入拼音后按 `Ctrl+Shift+Enter` 翻译当前候选（包括整句）；使用翻译热键翻译选中文本，无选区时读取剪贴板。
- 预览优先显示在光标附近，`Enter` 确认输入或替换原选区，`Esc` 取消。也可点击按钮操作。
- 等待期间继续编辑、切换到其他应用或无法确认原光标位置时，只展示结果，请复制后手动粘贴。
- 候选、选区和 OCR 共用设置中的目标语言及完成操作。预览可临时改语言并重新翻译，勾选“记住应用”后点击“保存偏好”，为该应用保存语言和操作；取消勾选并保存恢复全局默认。
- 截图翻译显示原文和译文，提供复制原文、复制译文及插入译文。语言临时变化或剪贴板被更新时，暂停自动复制／粘贴，等待手动确认。
- 推荐配套新版 HY2，以显示任务的连接、排队、模型准备和翻译阶段；文本不经临时文件或命令行参数传递。

## VV 直输助手

输入 `vv` 加命令可生成常用文本或打开工具：

| 命令 | 功能 | 示例 |
| --- | --- | --- |
| `vv rq` / `vv date` / `vv jr` | 当前或相对日期 | `vv rq mingtian`、`vv rq +3` |
| `vv sj` / `vv time` | 当前时间 | `vv sj` |
| `vv xq` / `vv week` / `vv zhou` | 星期 | `vv xq` |
| `vv num` / `vv upper` / `vv full` | 中文数字、大写或全角转换 | `vv num 12345` |
| `vv roman` / `vv hex` | 罗马数字或进制转换 | `vv hex 255` |
| `vv percent` / `vv bytes` | 百分比或容量格式 | `vv bytes 1048576` |
| `vv calc` / `vv convert` | 计算与单位换算 | `vv calc (2+3)*4` |
| `vv sym` / `vv fh` | 符号 | `vv sym punct` |
| `vv emoji` / `vv face` | Emoji | `vv emoji smile` |
| `vv unit` / `vv dw` | 常用单位 | `vv unit` |
| `vv dx` / `vv rmb` / `vv money` | 人民币大写 | `vv rmb 123.45` |
| `vv mail` / `vv email` | 邮箱片段 | `vv mail` |
| `vv url` / `vv site` | 网址片段 | `vv url` |
| `vv md` / `vv markdown` | Markdown 片段 | `vv md` |
| `vv cb` / `vv clip` / `vv paste` | 剪贴板候选 | `vv cb` |
| `vv hw` / `vv handwrite` / `vv sx` | 手写查字 | `vv hw` |
| `vvu` | 打开剪贴板管理器/快粘 | `vvu` |

`rq`、`sj` 等也可以不加 `vv` 直接输入。相对日期支持 `jintian`、`mingtian`、
`houtian`、`zuotian`、`+N`、`-N`、`xiazhouyi`、`monthstart`、
`monthend`、`nextmonthstart` 和 `nextmonthend` 等写法。

自定义短语示例：

```ini
;qq = name@example.com
;;r = 此致，敬礼
;sig = 此致\n敬礼
```

保存后可输入 `;qq`、`;;r`、`;sig` 或 `vv ;qq` 调出。

## 符号大全

右键托盘图标，选择「符号大全」。窗口每页显示 10 行 × 10 列符号，支持翻页；
点击目标编辑框后，再点选符号即可连续输入，窗口保持置顶，直接输入不改动剪贴板。
也可勾选「仅复制」，点选后在目标程序中按 `Ctrl+V` 粘贴。

内置 23 类离线符号，包括数学运算、希腊字母、物理单位、化学式及离子、上下标、
箭头、音乐、货币、数字序号、标点括号、几何图形、制表符、国际音标和表情图标等。
专业符号不依赖专业词库开关。搜索框支持中文常用名称、拼音别名、英文 Unicode 名称、
符号本身及 `U+03B1` 等编码；搜索会覆盖全部分类。`PgUp` / `PgDn` 翻页，
搜索框未编辑时按 `Esc` 关闭。最近使用仅保存在本次窗口会话中。

## 剪贴板

剪贴板后台采集默认关闭。启用后：

- 默认最多保留 60 条普通记录和 24 条置顶记录。
- 单条文本默认上限为 1,000,000 个 UTF-16 单元。已有配置保留原上限，可在“剪贴板 → 历史设置”中提高。换行、空行、制表符和首尾空格原样保存，超限会提示并跳过整条。
- 在“剪贴板 → 剪贴板诊断”查看运行时长、写入、读取失败、过滤及最近异常。诊断统计保存在内存中，重启引擎后清零，不包含剪贴板正文。
- 默认不按时间自动过期。
- 默认不记录来源进程，也不在候选元数据中展示内容预览。

即使后台采集关闭，主动打开剪贴板管理器、刷新或使用 `vvu` 仍会读取一次当前系统
文本剪贴板。全局隐私模式会同时禁止后台采集和按需披露。

## OCR 与截图

OCR 版默认在需要识别文字时加载模型。可开启“框选时预热识别模型”以提前加载，模型常驻由另一开关控制。

拖动框选时按住空格再松开鼠标，即使启用了松手立即完成也能临时进入标注。
选区停留时点击“标注”或按 Ctrl+A 可绘制矩形、椭圆、直线、箭头、画笔、编号、文字和纯黑遮挡。
点击色点或粗细按钮循环切换样式。文字工具先点击画面再输入，按 Enter 结束本段。
Ctrl+Z 撤销，Ctrl+Y 重做，Tab 移动工具栏。点击“返回”保留标注并返回选区操作。
有标注时选区锁定，撤销所有标注后可重新调整选区。结果窗口中的“应用”只更新预览，
需要再次复制或另存。此前已保存或复制的图片仍为原图。

固定贴图可拖动，滚轮缩放，双击按原尺寸适配可用空间，Ctrl+滚轮调整不透明度。
Ctrl+T 开启鼠标穿透，按标题栏显示的 Ctrl+Alt+Shift+数字键恢复该贴图。Esc 关闭活动贴图。
HDR 桌面框选优先尝试 DXGI 的浮点采集，按屏幕映射到 SDR 图片。驱动不支持时回退到普通采集。

智能框选后的快捷操作包括复制、另存、OCR、内置标注和固定。“完成”按钮会根据截图
设置提示默认动作。截图结果窗口保留当前图片，可连续执行这些操作；另存取消或某项
操作失败后仍可继续操作。关闭结果窗口会释放该窗口持有的图片。若本机缺少 OCR 组件，
截图工具栏会提示 OCR 未安装。
在“截图设置”中可以关闭结果窗口；取消另存或后续处理失败时仍会打开结果窗口以保留截图。
框选工具栏和结果窗口随屏幕缩放调整字体和按钮，窄窗口会自动换行。

OCR 安装包要求以下内容完整存在于安装目录：

```text
RapidOCRLite/rapidocrlite.dll
RapidOCRLite/models/PP-OCRv6_det_medium.onnx
RapidOCRLite/models/PP-OCRv6_det_small.onnx
RapidOCRLite/models/PP-OCRv6_rec_medium.onnx
RapidOCRLite/models/PP-OCRv6_rec_small.onnx
RapidOCRLite/models/ppocrv6_dict.txt
```

程序会根据 `package_manifest.sha256` 校验原生库和模型。快速档使用 `det_small` 和 `rec_small`，
均衡档使用 `det_small` 和 `rec_medium`，高精度档使用 `det_medium` 和 `rec_medium`。

开发环境首次准备或模型缺失时，运行
`powershell -ExecutionPolicy Bypass -File scripts/fetch_rapidocr_models.ps1` 下载并校验全部必需模型。

截图默认保存到 `%USERPROFILE%\Pictures\Kaixin Screenshots`，OCR 截图默认保存到
`%USERPROFILE%\Pictures\Kaixin OCR`；两者都可在设置中修改。截图图片本身是普通
PNG/JPEG 文件，不由 DPAPI 加密，请将保存目录视为敏感数据目录。

## 隐私与安全

### 安全默认值

- 剪贴板后台采集默认关闭。
- 所有工具全局热键默认关闭。
- 运行诊断默认仅记录 `error` 级别。
- 密码输入框和常见密码管理器进程自动视为敏感上下文。
- 可为进程配置“永不学习”“永不读取剪贴板”“永不显示候选”。
- `[privacy] enabled=1` 会强制 ASCII、隐藏候选、停止学习并禁止剪贴板访问。

建议的隐私配置：

```ini
[privacy]
enabled=1

[clipboard]
background_enabled=0

[diagnostics]
log_level=error
```

### 本地数据

| 数据 | 默认位置 | Windows 上的保护 |
| --- | --- | --- |
| 配置 | `%LOCALAPPDATA%\kaixin\kaixin.ini` | 当前用户目录 ACL；内容为明文 |
| IPC capability | `%LOCALAPPDATA%\kaixin\engine_capability.dat` | DPAPI + 文件 ACL |
| 本地加密备份 | %LOCALAPPDATA%\kaixin\user_dict.kxj.backups | 滚动保留三份，清空词库时删除 |
| 用户词库 | `%LOCALAPPDATA%\kaixin\user_dict.kxj` | AES-256-GCM 增量日志，密钥由 DPAPI 保护 |
| 剪贴板历史 | `%LOCALAPPDATA%\kaixin\clipboard_store.kxj` | AES-256-GCM 增量日志，密钥由 DPAPI 保护 |
| OCR 历史 | `%LOCALAPPDATA%\kaixin\ocr_history.sqlite` | 整库 DPAPI |
| 截图库索引 | `%LOCALAPPDATA%\kaixin\screenshot_library.sqlite` | 整库 DPAPI |
| 运行事件 | `%LOCALAPPDATA%\kaixin\runtime_events.sqlite` | 消息及详情字段 DPAPI |
| 截图图片 | 用户设置目录 | 普通 PNG/JPEG，不加密 |
| 诊断日志 | `%LOCALAPPDATA%\kaixin\logs` | 可能包含明文诊断信息 |

用户词库和剪贴板历史均由引擎进程管理，桌面工具通过已认证的本地管道访问。升级后这两项使用新的日志文件并从空状态开始，旧 SQLite 文件不会自动导入。

当前开发格式会拒绝旧版明文用户词库、剪贴板、OCR 和截图库数据库，不再自动读取或
迁移。升级本开发版本前，如不需要旧数据，可关闭输入法相关进程后删除对应旧文件。

### IPC 与进程加固

- 引擎命名管道拒绝远程客户端。
- 管道 DACL 仅允许 SYSTEM、管理员和当前登录会话。
- Lookup、学习、剪贴板解析等命令统一校验 DPAPI capability。
- Rust GUI/工具进程限制 DLL 搜索路径，并启用严格句柄、扩展点禁用和镜像加载策略。
- MSVC 目标启用 `/GS`、`/sdl`、Control Flow Guard、DEP、ASLR、CET 和高熵 ASLR。

这些措施主要防止其他 Windows 账户、远程管道客户端、离线复制和普通未授权调用。
它们不能防止已经以同一 Windows 用户身份运行的恶意程序读取剪贴板、模拟输入或调用
该用户可解密的 DPAPI 数据；管理员权限和已入侵的同用户会话也不在此隔离边界内。

分享诊断包之前，应检查日志、窗口标题、进程路径和截图路径是否含有隐私信息。

## 主题

主题位于 `skins/<id>/theme.json`。当前内置：

`light`、`dark`、`cherry-pop`、`forest-ink`、`high-visibility`、
`ink-violet`、`mint-glass`、`moon-ink`、`neon-night`、`nordic-frost`、
`paper-latte`、`retro-terminal`、`rose-gold`、`sea-salt`、
`sunlit-amber`。

主题格式参见 [皮肤主题规范](skin_theme_schema.md)。

## 从源码构建

电脑版已加入 172 个生活精选词和 35 对上下文搭配。在词库设置的“日常生活”分组中，
可开启“生活词汇扩展”以使用更多二至四字表达。该项默认关闭，不影响精选词。
详见[生活词库来源与维护](../data_sources/life/README.md)。

基础词库合并使用 `python scripts/optimize_lexicons.py` 更新。`lexicon/zh-ext` 的 27 个独立扩展词表来自维护的分类清单；
分类名称、默认开关、条数和哈希见 `shared/category_lexicons.json`。跨分类重合词保留，以维持各分类的独立开关。
两份三字基础来源合并为 `lexicon/zh/life_common_3char.txt`，来源保存在
`data_sources/lexicon_fragments/zh/`，重合项沿用完整来源权重，多音读法保留。药物名称统一为
`lexicon/zh-ext/medicine.txt`。迁移旧文件的清理清单为 `shared/retired_lexicon_files.json`，
覆盖安装时自动清理旧文件，避免重复加载。精选热词加权库继续独立保留。

旧版的 25 项扩展词库已停用；设置页及引擎会忽略遗留的旧版文件，升级安装时清理对应文件。
新版扩展、主词库和用户自定义词库继续保留；同名或同用途的新词库不代表包含旧版的全部词条。
退役清单维护在 `shared/retired_optional_lexicons.json`，修改后运行共享契约生成脚本。

长短语只从 `data_sources/kaixin/reviewed_long_phrases.tsv` 的完整表达清单生成，
不通过主语、动作、宾语的组合补足数量。词库质量规则维护在 `shared/lexicon_quality.json`，
运行 `python scripts/lexicon_quality.py --apply` 同步维护清单、已确认的词级读音及分类元数据；
不带参数只检查。正式打包会检查质量规则，阻止旧模板短语或错误读音重新进入安装包。
导入源快照保留原始内容，分类重建会应用维护规则；当前发布内容的数量与哈希见
`shared/category_lexicons.json`，历史导入报告不随清理改写。

从 Git 克隆源码后，可在 64 位 Windows 上用 PowerShell 和 Rust 打包。基础依赖：

- Git
- `rustup target add i686-pc-windows-msvc`
- Rust/Cargo 1.99.0（x64 MSVC 工具链，含 rustfmt 和 Clippy）
- CMake 3.20 或更高版本
- Visual Studio C++/MSVC 构建工具
- Windows PowerShell 5.1
- Inno Setup 6（生成安装包时）
- 本地 RapidOCRLite 原生库及模型

发布两个安装器时，默认执行代码测试和冒烟检查。

```powershell
cargo xtask release
```

也可运行 `build_latest_installers.cmd`。发布入口使用上海时间生成版本号，
在 `dist/` 输出带 OCR 和不带 OCR 的管理员安装器和记录文件大小、SHA-256 的 `release-<版本>.json`，
并将 `kaixin-source-<版本>.zip` 源码备份写入项目根目录。
自动化调用前设置 `KX_BUILD_NO_PAUSE=1` 可关闭结束暂停。

`cargo xtask check` 可单独检查源码、语料生成和词库。
传入 `--skip-tests` 会跳过代码测试和冒烟检查，并在发布报告中记录。词库、安装器版本及包体哈希仍会校验。
Python 3.12+ 用于开发暂存时的皮肤检查、离线词库维护和其他可选开发检查。

安装包在临时目录生成并完成配置的签名步骤，再发布到 `dist/`。
被替换的旧安装包保存在 `dist/previous-installers/`。
归档不自动删除，可按需手动清理；构建或签名失败不会提前删除旧安装包。

开发时可单独暂存纯输入法包：

```powershell
cargo xtask build --package-variants ime
```

常用参数：

```powershell
cargo xtask build --debug --package-variants ime
cargo xtask build --clean --no-inno
cargo xtask build --no-inno
cargo xtask build --package-variants ime
cargo xtask build --package-variants ocr
cargo xtask build --no-inno --portable-zip
cargo xtask build --no-inno --perf-smoke
cargo xtask build --dry-run
```

`cargo xtask build --quick` 复用同一版本下已记录指纹的 Rust 和 x64/x86 C++ 产物，重新生成暂存包。源码、产物或编译参数变化后需重建相应组件。`--skip-cargo` 和 `--skip-cmake` 可单独复用一个组件。
正式发布建议强制代码签名：

```powershell
$env:KX_SIGN_CERT_SHA1 = '<certificate thumbprint>'
cargo xtask release --sign-required
```

也可通过 `KX_SIGN_PFX` 和相关密码环境变量使用 PFX；执行
`cargo xtask build --help` 查看当前参数。`python build.py` 仍可作为转发入口。

主要产物：

```text
dist/kaixin-setup-ime-<version>-<timestamp>.exe
dist/kaixin-setup-ocr-<version>-<timestamp>.exe
dist/release-<version>.json
kaixin-source-<version>.zip
dist/kaixin-package-ocr/
```

## 验证

在仓库根目录执行 cargo xtask verify all。只检查性能和候选排序可运行 cargo xtask build --no-inno --perf-smoke，详见[性能与质量指南](PERFORMANCE_GUIDE.md)。

需要交互桌面的截图/WGC 测试在无桌面环境中会跳过。

在设置的“系统 / 诊断”页将日志级别切换到“性能”并保存，复现问题后点击
“导出性能日志”，可选择 `.log` 或 `.txt` 保存位置。导出在后台执行，包含版本、
架构、逻辑 CPU 数、最近性能事件和 P50/P90/P95/P99/最大延迟统计；排队、锁等待、
初始化、序列化和响应写入分别统计。响应写入不是完整往返延迟。未采集到样本时，
导出文件会给出开启性能日志的提示。排障结束后可将日志级别恢复为原来的级别。

候选结果缓存同时限制条数和估算内存：TSF 通用结果缓存及 Rust 完整/短查询缓存
各自最多 8 MiB，超限时驱逐旧结果，不改变候选查询结果。TSF 单字母缓存另保留
最多 26 项，每项最多 128 KiB。查询超时触发的引擎自动重启每 5 分钟最多 3 次，
已有的超时阈值和重启冷却仍生效。

OCR 仅使用 CPU。模型在 OCR 进程存续期间保留。
OCR 默认最多使用 4 个推理线程；仍可通过 `KAIXIN_OCR_INTRA_OP_THREADS` 或
辅助脚本的 `--intra-op-threads` 参数覆盖。常驻 OCR 子进程在 OCR 进程存续期间保留，不因空闲超时释放。

## 词库

| 目录 | 内容 |
| --- | --- |
| `lexicon/zh` | 中文主词库：热门基础候选和单字表，候选排序优先级较高 |
| `lexicon/zh-ext` | 中文扩展词库：分类、地域、纠音等补充词，频率会校准且排序优先级较低 |
| `lexicon/en` | 可重建的 20,000 词英文词库 |
| `data_sources` | 固定上游版本、许可证、哈希和生成说明 |

中文词库格式：

```text
词语<TAB>拼音<TAB>权重
```

英文词库格式：

```text
word<TAB>input-code<TAB>weight
```

来源和重建说明参见 [data_sources/README.md](../data_sources/README.md)、
[lexicon/en/README.md](../lexicon/en/README.md) 与
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。

## 仓库结构

```text
assets/          应用图标
data_sources/    词库上游数据、许可和生成说明
docs/            配置、皮肤、质量评测和开发文档
icons/           Windows 多尺寸图标
lexicon/         运行时中文及英文词库
pinyin-ime/      Rust 引擎、GUI 工具和评测程序
scripts/         验证、词库生成和安装检查脚本
skins/           候选窗主题
tsf-tip/         C++ TSF 前端、候选覆盖层和安装器
crates/kaixin-release/  开发构建、验证、暂存和管理员安装器发布
```

## 相关文档

- [配置项参考](config_reference.md)
- [皮肤主题规范](skin_theme_schema.md)
- [高 DPI / GDI 检查清单](high_dpi_gdi_checklist.md)
- [第三方组件声明](../THIRD_PARTY_NOTICES.md)
- [TSF 前端说明](../tsf-tip/README.txt)
- [公开仓库与发行资产布局](repository_layout.md)

## 安全问题

输入法会在本地处理用户输入、剪贴板和截图。请不要在公开 Issue 中粘贴输入内容、
诊断数据库、日志或截图。安全漏洞请按照 [SECURITY.md](../SECURITY.md) 提供的方式私下
报告。

## 许可证与再分发规则

开心输入法（Kaixin IME）由原作者 `ioio7896` 发起并开源，自行开发的代码和文档采用
[Apache License 2.0](../LICENSE) 授权。RapidOCR、OCR 模型、词库和手写数据等
第三方内容不自动适用该许可证，详细边界见 [LICENSE_SCOPE.md](../LICENSE_SCOPE.md) 和
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。

欢迎免费使用和再分发本项目，但须遵守以下署名与品牌边界：

- **原样分发**：允许直接以“开心输入法”名称分发未修改的官方源码或安装包，但必须完整保留原作者署名（`ioio7896`）、本项目主页链接以及 `LICENSE`、`NOTICE`、`LICENSE_SCOPE.md`、`THIRD_PARTY_NOTICES.md` 等许可声明，不得篡改或捆绑推广程序后冒充官方版。
- **修改 / 二次开发后再分发**：须依据 Apache-2.0 第 4(d) 条在 `NOTICE`、随附文档或“关于”界面保留“基于开心输入法（原作者：`ioio7896`）”的署名与项目链接，显著标明修改内容，并遵守第三方组件的原始许可证；同时不得冒充官方发布或暗示官方背书（建议另起名称或明确标注为非官方修改版）。

正式发布的安装包和便携包应同时提供 SHA-256 校验值。项目的
已知限制包括：仅支持 Windows；部分截图测试需要交互式桌面；OCR 变体依赖体积较大的
第三方运行时及模型；未提供已核验的 `s2t_chars.sqlite` 时源码构建会停用简繁映射并
保持原文输出；管理员权限或已被入侵的同用户会话不在本项目的隐私隔离边界内。

欢迎提交问题和改进，开发及提交要求见 [CONTRIBUTING.md](../CONTRIBUTING.md)。

## 游戏键盘直通与中文聊天

游戏未检测到可编辑聊天输入栏时采用键盘直通，Shift 奔跑、Ctrl/Alt 组合、数字与方向键交给游戏。
“应用兼容”中可选择全局及每游戏的输入策略：

- 自动识别聊天输入栏（新配置默认）：检测到可写、非密码的输入栏时自动启用中文；关闭输入栏后恢复直通。无法确认的自绘输入栏可用游戏聊天快捷键手动开启。
- 默认直通、手动中文聊天：打开游戏聊天框后，按游戏聊天快捷键启用中文。
  新配置默认 `Ctrl+Shift+Alt+G`，已有明确关闭或自定义的快捷键保持原设置。
  拼音为空时 Enter/Esc 结束聊天并把原按键交给游戏；有拼音时先处理选词或取消。
- 完全直通：普通按键、输入法热键和托盘工具热键均不接管，适合英文游戏。
- 始终中文：游戏中启用中文输入，Shift 与工具热键仍交给游戏。
- 自动识别仅在输入上下文与焦点都经过确认后启用，支持原生 Edit/RichEdit、明确的 TSF 文本区和提供可编辑接口的输入栏。

聊天会话只属于当前游戏窗口与进程，焦点或窗口切换后恢复之前的输入状态。
在直通期间已经按住的游戏键不会因进入聊天而被输入法接管自动重复。
候选查询在退出聊天时失效，避免旧查询结果重新显示候选栏。
托盘通过前台切换事件释放游戏中的工具快捷键，离开后恢复；此逻辑无需游戏提供 TSF 上下文。
游戏推荐档使用紧凑横排。自动位置优先跟随游戏输入框，也可逐游戏指定固定位置、偏移、缩放和显示器。

游戏测试向导先测试标准 TSF，再由用户确认选择 Unicode SendInput 或剪贴板粘贴并保存。
向导可为同一游戏分别学习聊天、搜索和取名输入框。选择用途后切回游戏，聚焦对应输入框并按游戏中文聊天热键。再次学习同一框可调整其用途。
游戏中文输入时，Enter 默认确认当前候选；松开后再按 Enter，游戏才会收到发送或确认键。输入英文 ID 时可在“应用兼容”里选择回车提交原拼音。候选还在加载时，在已确认的游戏输入框里按一次空格即可等待选词；修改拼音、取消或切窗会取消这次等待。
向导中的位置示意图支持拖动调整偏移和缩放；保存后需回到游戏重新确认实际候选位置。
聊天开启键触发后会短暂显示等待确认提示，启用后显示中文聊天状态。
在“应用兼容”中可调整游戏聊天提示的显示时间和大小；提示位置使用当前游戏候选栏的锚点。
游戏内一次上屏只使用一种方式，部分按键注入或失败不会立即换方式重试，避免重复文字。
系统接受注入事件不代表游戏已收到文本，仍需在目标游戏中确认。

## HY-MT2 翻译机联动

从 [HY2 翻译源码仓库](https://github.com/ioio7896/hy2-translator) 自行构建并安装，在「模型管理」下载或导入模型并准备好本地引擎后，输入法自动查找 `%LOCALAPPDATA%\Programs\Hy-MT2\hy-mt2-desktop.exe`。开发或自定义目录可在“设置 → 工具 → 中英翻译”选择 `hy-mt2-desktop.exe`，保存后点击“检测”启动服务并验证协议；也可通过 `HYMT_TRANSLATOR_EXE` 指定程序。旧配置键 `tools.wintranslator_path` 保留兼容，并可保存 HY-MT2 程序路径；明确配置的路径优先于自动发现。

候选、选区和 OCR 翻译使用独立结果卡片，不覆盖翻译机中正在编辑的文本。结果动作可选择显示、复制或粘贴，后两种通过后台结果回调执行。翻译期间剪贴板变化时保留用户的新内容；自动粘贴还检查前台窗口、进程、最近输入时间、焦点及光标，无法确认安全时显示结果卡片，支持手动插入原窗口。HY-MT2 模型和推理运行时由独立翻译机提供。

HY-MT2 使用独立的 `\\.\pipe\HyMT2.IME.Request`，不会占用旧 `WinTranslator.Request`。请求采用协议 v2、换行分隔 UTF-8 JSON，后台结果通过当前用户的 `Kaixin.Translate.Result.*` 命名管道返回。支持分块回传、结果查询补取和终态确认，同一会话的新请求取消旧请求；候选译文经用户确认后插入原窗口，不自动替换 TSF composition。

翻译设置支持目标语言、异步连接检测和取消后台任务。HY2 安装器注册 App Paths，输入法优先读取配置路径并支持注册路径和默认安装位置。后端保存模型运行配置并独立于 WebView 执行；输入法、桌面及浏览器共用有优先级的推理队列，长文本分块让出资源，短文本结果仅使用有容量限制的内存缓存。进度预览不会自动提交，模型必须完整结束且占位符校验通过才交付。

## 发布版本与验证

`cargo xtask release` 按上海时间生成 `年.月日.时分` 时间戳，数字段自动去除前导零，同步应用 Cargo 清单、锁文件和本文版本。C++ 和安装器直接读取 `VERSION`。

发布 Rust/Cargo 固定为 `release-toolchain.json` 中的 1.99.0，CI 使用同一版本。本地工具链不一致时，打包会在编译前报错。

正式打包默认检查暂存引擎和 x64/x86 TSF 的版本、协议及真实 `nihao` 握手，并运行三档 OCR 冒烟测试。可单独生成速度、内存和候选质量报告，详见 [分类评测说明](category-ranking-evaluation.md)。
