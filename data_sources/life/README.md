# 生活词库的来源与维护

Windows 版使用开心输入法 Android 版 2026-12-14 独立重建后的逐词来源表。
运行 `python scripts/import_life_lexicon.py` 即可离线生成两张中文词表并更新分类清单。
运行 `python scripts/lexicon_quality.py --apply` 也会在其他词表更新后执行这一步。

## 数据来源

- [万象拼音](https://github.com/amzxyz/rime-wanxiang/tree/0ea19e29e4d6db65727bb934376adb6ca90e7246/dicts)由 amzxyz 和贡献者维护，采用 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。安卓版从 jichu 提取词语和读音，利用 diming、mingren、yiren 排除专名，结合 jieba 0.42.1 词性筛选，去掉声调、规范拼音、合并项目表达并评分。上游作者未参与项目排序。
- `sources.tsv` 保存安卓生成结果，按 LF 计算的 SHA-256 为 `030ab1a9c939e244a45a8bd6187dec52aaf15430cffc591f34ba2a0e5e4abbc9`。前三列为词面、读音、安卓分数。其余列为 jichu 行号、原始权重、场景质量分及项目优先级行号。jichu 行号为零时查阅 `readings.tsv`。非零优先级行号对应 `priorities.txt`。两份项目清单由生成式 AI 辅助编写，分数不代表用户输入频次。
- `collocations.tsv` 保留安卓项目 `data_sources/language-model/collocations.tsv` 的 35 对日常搭配。前两列是前词和后词，第三列是相对强度。电脑版使用当前输入窗口的近期上屏内容匹配，不修改用户词库。

## 桌面端处理

重建时排除两个旧输出，按词面与常开及可选词表去重。已有词沿用原分类与分数，读音按 `shared/lexicon_quality.json` 的整词规则校正。过滤短语片段及不支持的读音。

- `lexicon/zh/life_selected.txt` 常开。精选词与常用词全拼重码时限制权重，简拼重码时限制在 6800 分以内。
- `lexicon/zh-ext/category_life_expansion.txt` 默认关闭。普通词由场景质量分和原始权重重新计分，上限 2400，同码时再限制为已有最高分的四分之三，最低 1 分。该表不参与默认语言模型的语料生成。
