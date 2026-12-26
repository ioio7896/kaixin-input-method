# 分类词库排序评测

人工回归集取自 `tests/category_ranking_cases.tsv`，日常、办公、专业、混拼和纠错各 64 条。混拼数据库是其中一组的副本，另外维护 8 条用户指南示例。专业词库默认关闭。请按[性能与质量指南](PERFORMANCE_GUIDE.md)重新生成测试数据、验证排序并记录运行环境。

## 语料来源说明

2026-11-11 词库审核将 `popular_three_char_cases.tsv` 中 7 个与拒收规则冲突的片段换为
`reviewed_complete_expression` 完整表达；这些替换行的 `rank_weight=1` 仅为占位，
不能作为词频来源。生成器从原独立语料窗口中排除已拒收片段后再抽样，生成校验会阻止
正向样例重新包含拒收词。
