# 开心输入法缓存优化指南

## 概述

本次优化引入了统一内存预算管理、动态容量调整、缓存预热和分层缓存策略，显著提升了内存使用效率和查询性能。

## 主要特性

### 1. 统一内存预算管理

所有缓存共享一个统一的内存预算，避免各个缓存独立膨胀导致总内存超标。

**配置选项：**
```ini
[engine]
unified_memory_budget_mb=32
```

**推荐值：**
- 4GB 系统内存：16-24 MB
- 8GB 系统内存：32-48 MB
- 16GB+ 系统内存：64-128 MB

### 2. 动态容量调整

根据系统内存压力和使用模式，自动调整缓存容量。

**配置选项：**
```ini
[engine]
enable_dynamic_capacity=true
memory_pressure_threshold_percent=80
```

**工作原理：**
- 监测系统内存使用率
- 当内存压力超过阈值时，优先驱逐冷数据
- 系统内存充足时，允许缓存扩展到预算上限

### 3. 缓存预热

自动识别高频查询键，优先保留在缓存中。

**配置选项：**
```ini
[engine]
enable_cache_prewarming=true
```

**优势：**
- 提高常用输入的命中率
- 减少重复查询的计算开销
- 自适应用户输入习惯

### 4. 分层缓存策略

将缓存条目分为热/温/冷三层，驱逐时优先清理冷数据。

**分层规则：**
- **热数据（Hot）**：访问次数 ≥ 10
- **温数据（Warm）**：访问次数 3-9
- **冷数据（Cold）**：访问次数 < 3

**驱逐策略：**
- 正常情况：LRU 驱逐
- 内存压力下：优先驱逐存活时间 > 60 秒的冷数据
- 保护热数据和温数据不被过早驱逐

## 配置示例

### 低内存系统（4GB）

```ini
[engine]
unified_memory_budget_mb=16
enable_dynamic_capacity=true
enable_cache_prewarming=true
memory_pressure_threshold_percent=75
prefix_cache_capacity=192
final_lookup_cache_capacity=64
short_lookup_cache_capacity=96
```

### 标准系统（8GB）

```ini
[engine]
unified_memory_budget_mb=32
enable_dynamic_capacity=true
enable_cache_prewarming=true
memory_pressure_threshold_percent=80
prefix_cache_capacity=384
final_lookup_cache_capacity=128
short_lookup_cache_capacity=192
```

### 高性能系统（16GB+）

```ini
[engine]
unified_memory_budget_mb=64
enable_dynamic_capacity=true
enable_cache_prewarming=true
memory_pressure_threshold_percent=85
prefix_cache_capacity=512
final_lookup_cache_capacity=256
short_lookup_cache_capacity=256
```

## 性能监控

缓存系统提供详细的性能指标：

- 各类缓存的命中率
- 缓存驱逐次数
- 峰值内存使用
- 当前内存使用百分比

## 故障排查

### 问题：输入响应变慢

**可能原因：**
- 内存预算设置过小
- 频繁触发缓存驱逐

**解决方法：**
1. 增大 `unified_memory_budget_mb`
2. 提高 `memory_pressure_threshold_percent`
3. 检查系统内存是否充足

### 问题：内存占用过高

**可能原因：**
- 内存预算设置过大
- 动态调整未生效

**解决方法：**
1. 减小 `unified_memory_budget_mb`
2. 降低 `memory_pressure_threshold_percent`
3. 确保 `enable_dynamic_capacity=true`

### 问题：某些常用词查询慢

**可能原因：**
- 缓存预热未启用
- 缓存容量不足

**解决方法：**
1. 确保 `enable_cache_prewarming=true`
2. 适当增加对应缓存的容量

## 技术细节

### 内存预算计算

```
总预算 = unified_memory_budget_mb * 1024 * 1024
各缓存上限 = 总预算 / 4（动态模式）或固定 8MB（静态模式）
```

### 访问计数与分层

```
访问次数 >= 10 → 热数据
访问次数 >= 3  → 温数据
访问次数 < 3   → 冷数据
```

### 驱逐优先级（内存压力下）

1. 冷数据 + 存活时间 > 60 秒
2. 其他冷数据
3. LRU 顺序驱逐所有数据

## API 变更

新增公开函数：

```rust
pub fn adjust_cache_capacities_for_system_memory()
pub fn get_cache_statistics() -> String
```

新增配置字段：

```rust
pub struct EngineTuning {
    // ... 原有字段 ...
    pub unified_memory_budget_mb: usize,
    pub enable_dynamic_capacity: bool,
    pub enable_cache_prewarming: bool,
    pub memory_pressure_threshold_percent: usize,
}
```

## 兼容性

- 保持所有现有 API 兼容
- 未配置新选项时使用默认值
- 现有配置文件无需修改即可工作
