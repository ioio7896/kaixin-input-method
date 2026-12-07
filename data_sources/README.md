# 开心输入法数据来源

本目录只保存构建内置词库所需的可追溯原始数据，不会被运行时词库加载器直接扫描。

`kaixin/reviewed_long_phrases.tsv` 是当前长短语主库的完整表达维护清单。
原有组合句经筛选后不再按固定数量补齐；运行 `python scripts/lexicon_quality.py --apply`
可重建。`shared/lexicon_quality.json` 记录已确认的词级读音修正，分类合并与重导入同时
应用语序和搭配检查。归档的分类源快照保持原样，当前输出的数量与哈希以
`shared/category_lexicons.json` 为准，原始导入报告继续用于追溯。

## 安卓分类词库同步至 Windows（2026-10-07）

- `lexicon_fragments/zh-ext/category_*.txt` 保存安卓本轮扩充的 78 个分类快照；来源、数量和 SHA-256 见 `shared/category_lexicons.json` 及 `lexicon/windows-category-import.json`。
- 项目词表及匹配的请求/状态模板由生成式 AI 辅助整理，未使用用户消息或私人输入；语料补充来自固定版本 jieba 0.42.1 的本地 `dict.txt`，按词频、词性和简体拼音有效性筛选。拼音由 pypinyin 0.55.0 生成并应用项目多音词校正。
- 随 Windows 包保留 `lexicon/category-LICENSE.jieba.md` 和 `lexicon/category-LICENSE.pypinyin.md`。Windows 自身重建只使用已归档的 UTF-8 源片段，不依赖安卓目录或额外 Python 包。
- 同步：`python scripts/sync_android_category_lexicons.py --android-root "../开心输入法and"`。常规分类重建继续使用 `scripts/merge_zh_ext_lexicons.py`；分类频次不重复百分位归一化。

## rust-pinyin

- crate：`pinyin 0.10.0`
- 上游：<https://github.com/mozillazg/rust-pinyin>
- crates.io 校验和：`16f2611cd06a1ac239a0cea4521de9eb068a6ca110324ee00631aa68daa74fc0`
- 许可证：MIT，原文见 `pinyin/LICENSE`
- 本项目处理：用于给项目自维护词语生成拼音，并生成 `pinyin_supported_chars.txt`。多音词读音由 `kaixin/polyphone_corrections.tsv` 覆盖。

## chinese-surnames

- 上游 npm 包：<https://github.com/stevemao/chinese-surnames>
- 版本：`1.0.0`（npm 归档：`chinese-surnames-1.0.0.tgz`）
- 许可证：MIT，原文见 `data_sources/chinese_surnames/LICENSE`
- 本项目处理：从上游 `index.json` 生成 `data_sources/lexicon_fragments/zh-ext/chinese_surnames.txt`，补充无声调普通话拼音及姓氏专用异读。该片段用于保留历史来源记录。

## wordfreq

- 包：`wordfreq 3.1.1`
- 上游：<https://github.com/rspeer/wordfreq>
- 许可证：Apache License 2.0
- Copyright 2022 Robyn Speer
- 本项目处理：按英文频率顺序选取常用词，过滤非 ASCII、单字母、重复及不适合主动候选的粗俗词，并补充少量电脑/开发常用词，生成 `lexicon/en/kaixin_common_english.txt`。
- 重建：从项目根目录运行 `python -m pip install ".[lexicon]"`，然后运行 `python scripts/generate_common_english.py`。

## 自维护数据

- `kaixin/polyphone_corrections.tsv`：用于给其他词库生成标准拼音的多音词校正表；可选第三列为 `exact` 或 `substring`，省略时按 `substring` 处理。
- `kaixin/core_priority_corrections.tsv`：多音校正中需要 Core 排序优先级的读音；其余已在 `lexicon/zh` 存在的读音直接沿用普通词库，缺失的读音生成到始终启用的 `lexicon/zh/kaixin_recall.txt`。
- `kaixin/recall_phrases.tsv`：从高优先级基础候选移出的低优先级词语和单字读音。
- `kaixin/pronunciation_aliases.tsv`：运行时可接受读音与多音字表；同一个词语或单字可以用不同拼音和独立权重出现多次，不会传播到其他词条。
- `kaixin/common_phrases.tsv`：基础日常候选覆盖表；用于补足分类词表不覆盖的常用词和候选质量回归用例。
- `lexicon_fragments/zh-ext/people_names.txt` 保存现行人物姓名与复姓的读音和排序分数。分类重建从此表生成 `lexicon/zh-ext/people_names.txt`。
- `lexicon_fragments/zh-ext/animal_common_5000.txt`：项目作者使用生成式 AI 辅助生成、整理并人工筛选的
  动物候选池；运行时 `animals.txt` 只取高频优先的前 500 条，权重统一为 6000。
- 上述项目自维护表，以及行政区划和杭州本地词库，由项目作者使用生成式 AI 辅助添加、
  整理或生成；声明日期、覆盖范围和仍待补充的生成记录见
  `docs/licenses/AI_DATA_PROVENANCE.md`。

`lexicon_fragments/zh-ext/` 保存分类词库的可追溯源片段；
`scripts/merge_zh_ext_lexicons.py` 按“词语 + 输入码”去重、同项保留最高权重，生成
`lexicon/zh-ext/` 的分类词库；当前为 99 个，默认开启 48 个。
逐分类条数、分数范围及默认值由 `scripts/lexicon_quality.py --apply` 生成到
`docs/lexicon-inventory.md`，以当前 `shared/category_lexicons.json` 为准。

## 词库审核维护（2026-11-11）

- `kaixin/reviewed_common_phrases.tsv` 生成始终启用的 `lexicon/core/kaixin_reviewed_common.txt`，参与全拼、简拼和混拼索引。
  2026-12-01 在原有 39 条日常与办公表达上新增 400 条生活词语，其中三字 120 条、四字 160 条、五字 120 条。
  新词按使用场景设为 9200、9400、9600、9800 四档。候选索引和发布语料均保留这些人工优先级。
- `kaixin/hot_terms_20261027.tsv`：完整保留原有 500 条用户选定表达，记录场景优先级、
  输出归属和理由；分数为人工优先级，非实测词频。36 个与普通 Base 同词同读音的键
  合并到原基础文件，其余写入热词增量文件。Core、分类开关及不同读音的记录不据此删除。
- `shared/lexicon_quality.json` 维护精确词级读音修正和保留例外；
  `shared/short_phrase_quality.json` 只按完整词条拒收残缺表达，保留复核理由及源位置。
- `pinyin-ime/data/pinyin_character_readings.txt` 是 MIT 许可 rust-pinyin 0.10.0 的字音快照，
  与常用字表一起由 `build_ai_lexicons` 重建。离线校验叠加项目单字读音覆盖及排除表，
  再应用词级例外；地名、人名和古语专读不会推广到同字的其他词语。
- 执行 `python scripts/lexicon_quality.py --apply` 可重建上述维护输出、更新分类元数据及清单。
  导入归档保持原样；再次合并或重导入后同样应用维护规则。

`lexicon_fragments/zh/life_common_3char_tail_15000.txt` 保存 wordfreq 三字词长尾的
来源记录，由 `scripts/build_life_common_3char_20000.py` 生成。当前 15,000 个词语已全部
存在于运行时热词库，因此该文件不参与运行时加载或安装包打包；旧安装目录若仍有同名文件，
词库加载器也会忽略。

项目自维护中文词库和字符表可通过 `scripts/regenerate_lexicons.ps1` 重现；英文词库通过
`scripts/generate_common_english.py` 单独重现。

8105 个常用单字词库由 `scripts/generate_single_char_lexicon.py` 生成。固定版本
wordfreq 3.1.1 的原始单字顺序保存在 `kaixin/single_char_wordfreq_order.txt`；
前 500 字维持该顺序，余下字符按 `lexicon/zh/life_common_2char_125000.txt`
中的词条名次加权排序。同分时依次参考 `lexicon/zh/life_common_3char.txt`
中的词条名次和原单字顺序。输出仅包含 `pinyin_supported_chars.txt` 中引擎可读的汉字，
权重按排序名次严格降序映射到 10000～1，并非实测字频。普通重建可离线运行；
更新原始单字顺序时需安装 wordfreq 3.1.1 并加 `--refresh-source`。

现代短语词库由 `scripts/build_common_phrase_lexicons.py` 从 wordfreq 中文频率排序
和项目维护的聊天/办公常用表达生成；通用词库输出到 `lexicon/zh/`，聊天和办公源片段
写入 `lexicon_fragments/zh-ext/`，再合并为 `lexicon/zh-ext/daily_communication.txt`。

现代 AI、软件云、互联网产品和编程框架词库由
`scripts/build_modern_it_lexicons.py` 从 wordfreq 中文频率排序及项目维护的技术实体
生成，源片段写入 `lexicon_fragments/zh-ext/` 并合并为
`lexicon/zh-ext/technology.txt`；其中 ASCII/中英混合实体使用显式输入码保留大小写、
符号和产品名写法。

## 第一阶段高频中文词库扩充（2026-11-24）

- 源片段保存在 `data_sources/lexicon_fragments/phase1/`（`brands_seed.txt`、
  `dining_seed.txt`、`daily_chat_seed.txt`、`office_seed.txt`、`modern_hot_seed.txt`），
  采用项目自维护 + AI 辅助整理，按 Apache License 2.0 提供；离线重建脚本为
  `scripts/expand_phase1_lexicons.py`，仅依赖仓库内固定 `rust-pinyin` 字音表、
  既有已校验词库统计主读音及项目多音校正表，不引入不兼容协议的第三方词库。
- 扩充 5 个默认开启的高频薄弱层：
  - 品牌与应用 `lexicon/zh-ext/category_brands.txt`（55 → 2,549 条，含常见数码/App/汽车/消费品牌与中英混写）
  - 美食烹饪与餐饮 `lexicon/zh-ext/category_dining.txt`（329 → 4,765 条）
  - 聊天与社交 `lexicon/zh-ext/daily_communication.txt`（635 → 4,132 条，含日常社交中英混写）
  - 办公协作与职场 `lexicon/zh-ext/category_office.txt`（834 → 2,751 条，含办公软件与职场中英混写）。复核拼音后合并了两条同词同音记录，现有 2,748 个不同词形。
  - 精选常用四字词 `lexicon/zh/life_common_4char.txt`（5,000 → 12,500 条）。保留原 5,000 条的读音、分值与相对顺序。新增 7,500 条按分值排入原词之间及其后，新增条目分值均低于 3,500。
  - 2024–2026 现代热词 `data_sources/kaixin/modern_life.tsv` 由 484 条增至 1,006 条，其中 970 条写入 `lexicon/zh/modern_life.txt`，36 条归并至基础词库。阶段热词 `data_sources/kaixin/seasonal_hot_terms.tsv` 及其生成词库均由 49 条增至 319 条。
- 跨文件拼音复核修正了 11 处读音差异。保留有不同义项或用法的读音，包括品牌与普通词「脉脉」、两地品牌读法「壳牌」、口语「这个项目」「这个产品」及地区读法「一针见血」。既有异读「率」「穿着」「大夫」「朝阳」「口角」也继续可用。 [片仔癀说明书](https://www.pzhchina.com/gscp/info_46.aspx?itemid=156&lcid=1) · [会稽山公司章程](https://static.cninfo.com.cn/finalpage/2025-11-15/1224806774.PDF) · [壳牌中国名称说明](https://www.shell.com.cn/about-us/who-we-are/shell-china-history/years-of-wonderful-stories-to-share/the-story-behind-the-name.html) · [教育部《重编国语辞典》](https://dict.revised.moe.edu.tw/dictView.jsp?ID=149593&la=0&powerMode=0)
- 已通过 `scripts/lexicon_quality.py --apply`、`scripts/check_lexicon_syllables.py --strict-syllable-count`
  与 `scripts/check_lexicon_coverage.py` 校验，并同步更新 `shared/category_lexicons.json`、
  `crates/kaixin-core/src/category_lexicons.generated.rs` 与 `docs/lexicon-inventory.md`。
- `tests/phase1_lexicon_cases.tsv` 记录新增词及读音复核用例，涵盖全拼、简拼、中英混输和既有高频候选。用 `scripts/build_input_cases_sqlite.py --source tests/phase1_lexicon_cases.tsv --output dist/phase1-lexicon-cases.sqlite` 生成用例库，再用 `input_eval --cases dist/phase1-lexicon-cases.sqlite --engine-profile runtime-hot-cold --lexicon dist/kaixin-package-ime/lexicon` 复测。
