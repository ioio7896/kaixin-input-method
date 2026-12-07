# 许可证适用范围

除下列例外外，本仓库由开心输入法项目自行开发的源代码和文档按根目录
[`LICENSE`](LICENSE) 中的 Apache License 2.0 授权。

Apache-2.0 **不自动覆盖**仓库中标明为第三方作品的数据、模型、代码或二进制文件。
这些内容继续适用各自的上游许可证：

| 路径 | 许可证或状态 | 说明 |
| --- | --- | --- |
| `dist/vendor-reference/RapidOCR-3.9.0/` | Apache-2.0（上游参考工程） | 本地参考副本不参与构建。OCR 模型须按 `docs/licenses/OCR_MODELS.md` 单独核验 |
| `crates/kaixin-core/src/handwrite_lookup/` 中的匹配器 | LGPL-3.0 | 见目录内 `NOTICE.md` 和 `LICENSE-LGPL` |
| `crates/kaixin-core/src/handwrite_lookup/data/mmah.bin` | Arphic Public License | 见目录内 `LICENSE-APL` |
| `data_sources/pinyin/` | MIT | 见该目录 `LICENSE` |
| `lexicon/en/` 中源自 wordfreq 的内容 | Apache-2.0 | 见该目录 README 和许可证说明 |
| 其他在 `THIRD_PARTY_NOTICES.md` 中列出的组件 | 各自许可证 | 以随附许可证和上游声明为准 |

## 再分发与署名规则

本项目（开心输入法 / Kaixin IME）由原作者 `ioio7896` 发起并开源，主页位于
<https://github.com/ioio7896/kaixin-input-method>。任何人再分发本项目的源码、安装包或衍生作品时，须同时区分并遵守以下规则：

1. **原样再分发（软件站、网盘、镜像或企业内网分发）**
   - 允许继续使用“开心输入法”名称分发未修改的官方源码或安装包。
   - 必须完整保留原作者署名（`ioio7896`）、官方仓库链接，以及随附的 `LICENSE`、`NOTICE`、`LICENSE_SCOPE.md`、`THIRD_PARTY_NOTICES.md` 和 `licenses/` 目录。
   - 不得篡改安装包、植入广告/推广组件或删除版权声明后仍以官方版名义分发。

2. **修改或二次开发后再分发**
   - 必须依据 Apache License 2.0 第 4(d) 条，在 `NOTICE`、随附文档或软件“关于”界面中保留“基于开心输入法（Kaixin IME），原作者：ioio7896”的署名及原始仓库链接。
   - 必须在被修改的文件中显著标明已作出的更改，并继续遵守所有第三方组件（如 LGPL-3.0、MPL-2.0、APL、MIT、Apache-2.0、Ubuntu Font Licence 1.0 等）的原许可证义务。
   - `assets/`、`icons/` 中的项目品牌名称和图标随源码提供，但 Apache-2.0 不授予商标权，不得使用“开心输入法”的名称或标识冒充官方版本，也不得暗示获得原作者的官方认可、赞助或背书（建议为大幅修改版本使用独立名称，或明确标注为“基于开心输入法的非官方修改版”）。

提交贡献即表示你有权提交该内容，并同意按照 Apache-2.0 授权该贡献；明确标为
第三方同步或补丁的内容除外，其许可证必须在提交中单独说明。
