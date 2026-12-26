# 候选质量与输入延迟

每次调词或修改解码器，先固定词库、配置和用户词典，再比较候选和耗时。请记录提交号、词库哈希、CPU、是否启用冷词库、构建类型和预热次数。并行构建时的计时不适合比较版本。

## 数据和验收

| 数据 | 采样 | 目标 |
|---|---|---|
| tests/input_cases.sqlite | 日常、办公、专业、混拼、纠错共 320 条 | 首选 ≥ 98%，前三 ≥ 99.5% |
| tests/mixed_pinyin_cases.sqlite | 上述混拼组的 64 条 | 查看混拼误差，避免重复计数 |
| tests/guide_cases.sqlite | 8 条公开示例 | 首选 100% |
| 完整查询 | 每条输入一次送入引擎 | P99 ≤ 40 毫秒 |
| 增量查询 | 每次增加一个字母，按前缀采样 | P99 ≤ 10 毫秒 |

这些门槛用于人工维护的回归集。样例分组等权，不能据此推断日常打字的真实命中率。专业组覆盖默认设置下的基础表达，测试可选专业词库时应另存报告并标明开关。

## 复现步骤

从项目根目录执行以下命令。第一条检查 SQLite 与 TSV 的内容和顺序一致，第二条构建并评测暂存词库。

```powershell
python -B -m unittest discover -s scripts -p test_input_benchmark_report.py
cargo xtask build --no-inno --perf-smoke
```

修改人工样例后，可用以下命令重新生成数据库。

```powershell
python scripts/build_input_cases_sqlite.py --all
```

已构建发布版工具和暂存包时，可单独定位问题。在新的 PowerShell 窗口使用空的临时用户目录，防止真实用户学习记录影响排序。

```powershell
$profileRoot = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$env:LOCALAPPDATA = $profileRoot.FullName
$env:APPDATA = $profileRoot.FullName
$env:SRF_USER_DICT_PATH = Join-Path $profileRoot.FullName 'user_dict.kxj'
$env:KAIXIN_MODEL_DIR = (Resolve-Path dist/kaixin-package-ime/model-data).Path
$lex = 'dist/kaixin-package-ime/lexicon'
$bin = 'pinyin-ime/target/release'
& "$bin/input_eval.exe" --lexicon $lex --cases tests/guide_cases.sqlite --interactive --min-top1 100
& "$bin/input_eval.exe" --lexicon $lex --cases tests/input_cases.sqlite --interactive --min-top1 98 --min-top3 99.5
& "$bin/input_perf.exe" --lexicon $lex --cases tests/input_cases.sqlite --all-cases --warmup 0 --iterations 1
& "$bin/input_perf.exe" --lexicon $lex --cases tests/input_cases.sqlite --all-cases --warmup 0 --iterations 1 --incremental
```

去掉 --interactive 可直接评测完整输入。逐键评测会依次查询各个前缀，只用最终候选计算一次命中率。--all-cases 保留原始次序和重复输入，不能用默认的小样本代替完整评测。预热后重复同一批输入有助于诊断缓存效果，请将其与首轮分开报告。

## 查找性能瓶颈

- 先看未命中样例。区分缺词、完整拼音和简拼切分竞争、同音排序、纠错过度。新增通用词经审核后加入基础表，行业长尾词留在可选分类。另测置顶词和上下文切换。
- 混拼切分限制搜索宽度，沿用近期前缀并检查过期请求。比较调整前后的长输入、回删、连续首字母和边界重键，确认候选质量未下降。
- 缓存同时考虑容量与内存压力。以引擎命中计数的实际增量校验热查询，记录冷、热查询耗时和进程工作集。估算的缓存占用与进程工作集分开解释。
- 在设置的系统诊断页开启性能日志，分别查看首批候选、完整候选、排队、锁等待和候选窗绘制。引擎基准不包括宿主、IPC 和屏幕显示。给 input_perf 的普通查询加上 --stages，工具会额外输出各阶段的样本数和耗时分位数。只统计有该阶段的请求，不能相加各阶段的 P99。用真实应用连续打字、回删和换焦点后再判断用户感受。
- 带原生 IPC 与内存采样的报告可运行 python scripts/input_benchmark_report.py --lexicon dist/kaixin-package-ime/lexicon --output dist/input-benchmark-manual。需要当前 Windows 账户能正常使用 DPAPI。失败时保留错误，不应将缺失样本记为零。

## 发布

cargo xtask release 默认生成两个安装器、源码备份与带 SHA-256 的发布清单。--skip-tests 会跳过代码测试与冒烟检查，使用时需另行说明实测范围。安装后按 [宿主回归清单](tsf-host-regression.md) 检查 32 位和 64 位应用。
