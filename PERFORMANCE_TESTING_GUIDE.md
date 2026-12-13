# 开心输入法性能测试指南

## 概述

本项目包含全面的性能测试和压力测试套件，用于确保输入法引擎在各种场景下的性能表现。

## 性能测试工具

### 1. performance_benchmark - 综合性能基准测试

这是新增的全面性能测试工具，提供以下测试模式：

#### 功能特性
- **延迟测试**：单字、短词、长句的查询延迟分析（P50/P95/P99/P99.9）
- **缓存命中率测试**：分析缓存效率和性能提升
- **并发压力测试**：模拟多线程并发查询场景
- **内存泄漏检测**：长时间运行监控内存增长
- **详细报告**：生成JSON和HTML格式的性能报告

#### 使用方法

```bash
# 构建工具
cargo build --release --bin performance_benchmark --features dev-tools

# 运行全面测试（推荐）
target/release/performance_benchmark.exe --mode all --output-json results.json --output-html report.html

# 仅运行延迟测试
target/release/performance_benchmark.exe --mode latency --iterations 5000

# 运行缓存测试
target/release/performance_benchmark.exe --mode cache --workload-size 10000

# 运行并发压力测试
target/release/performance_benchmark.exe --mode stress --threads 8 --duration 120

# 运行内存泄漏检测
target/release/performance_benchmark.exe --mode memory-leak --duration 300
```

#### 命令行参数

| 参数 | 说明 | 默认值 |
|------|------|--------|
| `--mode` | 测试模式：all, latency, cache, stress, memory-leak | all |
| `--iterations` | 延迟测试迭代次数 | 1000 |
| `--threads` | 并发测试线程数 | 4 |
| `--duration` | 压力/内存测试持续时间（秒） | 60 |
| `--workload-size` | 测试输入数量 | 1000 |
| `--output-json` | JSON报告输出路径 | - |
| `--output-html` | HTML报告输出路径 | - |
| `--lexicon` | 词库目录路径 | lexicon |

### 2. input_perf - 原有性能测试工具

这是已有的性能测试工具，专注于引擎内部的详细性能分析。

```bash
# 运行基本性能测试
cargo run --release --bin input_perf --features dev-tools -- --mode plain --iterations 3

# 测试选词反馈后的性能
cargo run --release --bin input_perf --features dev-tools -- --mode post-feedback

# 测试上屏后的性能
cargo run --release --bin input_perf --features dev-tools -- --mode post-commit

# 并发压力测试
cargo run --release --bin input_perf --features dev-tools -- --mode concurrent --threads 8

# E2E管道测试
cargo run --release --bin input_perf --features dev-tools -- --mode e2e-pipe
```

## 边界条件测试

在 `crates/kaixin-core/src/core/lookup_tests.rs` 中新增了15个边界条件测试：

1. **空输入处理** - 验证空字符串输入不会导致崩溃
2. **超长输入** - 测试200+字符输入的鲁棒性
3. **特殊字符** - 验证特殊符号处理
4. **Unicode边界** - 测试各种Unicode字符
5. **查询一致性** - 确保多次查询结果一致
6. **快速连续查询** - 模拟快速打字场景
7. **大小写混合** - 验证大小写不敏感
8. **空白字符处理** - 测试前后空格和空白
9. **候选数量合理性** - 检查返回候选数量范围
10. **并发访问** - 多线程并发查询测试
11. **分数单调性** - 验证候选分数递减
12. **数字输入** - 测试纯数字输入
13. **重复字符** - 测试重复字符序列
14. **性能退化检测** - 确保长时间运行不退化

运行边界测试：

```bash
# 运行所有lookup边界测试
cargo test --package kaixin-core --lib core::lookup_tests -- --nocapture

# 运行特定测试
cargo test --package kaixin-core lookup_handles_empty_input_gracefully
```

## CI/CD 集成

GitHub Actions工作流 `.github/workflows/performance-tests.yml` 提供自动化性能测试：

### 触发条件
- 每次push到main分支
- Pull Request
- 每天凌晨2点UTC（定时任务）
- 手动触发（workflow_dispatch）

### 测试任务

1. **performance-benchmark** - 全面性能基准测试
   - 运行完整测试套件
   - 生成JSON和HTML报告
   - 上传测试结果为artifacts
   - 检测性能回归和内存泄漏

2. **unit-tests-with-performance** - 单元测试（性能聚焦）
   - 运行lookup边界条件测试
   - 执行核心性能测试

3. **performance-comparison** - PR性能对比
   - 对比PR分支和base分支的性能
   - 检测性能回归（>20%警告）
   - 在PR中展示对比结果

### 性能门禁阈值

CI会自动检查以下性能指标：

- **单字查询P99延迟** < 50ms
- **短词查询P99延迟** < 100ms
- **缓存命中率** > 50%
- **无内存泄漏**

如果超过阈值，CI会失败并报告具体问题。

## 性能基准参考值

根据实际测试，以下是典型性能指标（Windows 10, 8核CPU）：

| 指标 | 目标值 | 说明 |
|------|--------|------|
| 单字P95延迟 | < 10ms | 95%查询在10ms内完成 |
| 单字P99延迟 | < 50ms | 99%查询在50ms内完成 |
| 短词P95延迟 | < 50ms | 2-4字短词查询 |
| 短词P99延迟 | < 100ms | 2-4字短词查询 |
| 长句P95延迟 | < 150ms | 6-10字长句查询 |
| 缓存命中率 | > 70% | 热点查询缓存效率 |
| QPS（4线程） | > 1000 | 每秒查询数 |
| 内存增长 | < 20% | 长时间运行内存增长率 |

## 性能优化建议

如果性能测试发现问题，可以考虑：

1. **查询优化**
   - 检查lookup_full实现
   - 优化缓存策略
   - 减少不必要的内存分配

2. **缓存优化**
   - 增加缓存大小
   - 优化缓存键策略
   - 实现多级缓存

3. **并发优化**
   - 减少锁争用
   - 使用读写锁替代互斥锁
   - 考虑无锁数据结构

4. **内存优化**
   - 检查内存泄漏
   - 优化数据结构
   - 实现对象池

## 报告解读

### JSON报告格式

```json
{
  "timestamp": "2026-12-11 10:30:00",
  "system_info": {
    "os": "windows",
    "arch": "x86_64",
    "num_cpus": 8
  },
  "single_char_latency": {
    "metric_name": "Single Character Lookup",
    "sample_count": 1000,
    "mean_us": 1234.56,
    "p50_us": 1000,
    "p95_us": 2500,
    "p99_us": 5000,
    "p999_us": 10000
  },
  "cache_stats": {
    "total_lookups": 2000,
    "cache_hits": 1500,
    "hit_rate_percent": 75.0
  },
  "stress_test": {
    "total_queries": 50000,
    "queries_per_second": 1250.5,
    "thread_count": 4
  },
  "memory_leak_detected": false
}
```

### HTML报告

HTML报告提供可视化的性能指标展示，包括：
- 系统信息
- 各类查询的延迟分布
- 缓存命中率分析
- 并发压力测试结果
- 内存使用情况

报告使用绿色/橙色/红色标识性能状态。

## 持续监控

建议：

1. **每日运行** - 通过GitHub Actions定时任务每日运行性能测试
2. **PR检查** - 每个PR必须通过性能测试
3. **性能趋势** - 保存历史测试结果，分析性能趋势
4. **告警机制** - 性能回归超过阈值时及时告警

## 故障排查

### 性能回归

如果发现性能回归：

1. 检查最近的代码变更
2. 对比回归前后的性能报告
3. 使用profiler工具定位热点
4. 运行更详细的性能分析

### 内存泄漏

如果检测到内存泄漏：

1. 查看memory_samples中的内存增长趋势
2. 使用内存profiler工具定位泄漏源
3. 检查是否有未释放的资源
4. 验证缓存清理逻辑

### CI失败

如果CI性能测试失败：

1. 查看失败的具体指标
2. 下载artifacts查看详细报告
3. 本地复现问题
4. 修复后重新运行测试

## 相关资源

- [性能测试工具源码](pinyin-ime/src/bin/performance_benchmark.rs)
- [边界测试源码](crates/kaixin-core/src/core/lookup_tests.rs)
- [CI配置](.github/workflows/performance-tests.yml)
- [input_perf工具](pinyin-ime/src/bin/input_perf.rs)
