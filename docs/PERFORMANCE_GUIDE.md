//! 性能优化配置和建议
//! 
//! 本文档总结了开心输入法的性能优化方案

# 开心输入法性能优化指南

## 编译优化

### 1. Release 构建优化
```toml
[profile.release]
opt-level = 3
lto = true
codegen-units = 1
strip = "symbols"
panic = "abort"
```

### 2. 增量构建优化
开发时使用：
```bash
cargo build --profile dev
```

生产构建使用：
```bash
cargo build --profile release-optimized
```

### 3. 目标 CPU 优化
在 `.cargo/config.toml` 中启用：
```toml
[build]
rustflags = ["-C", "target-cpu=x86-64-v2"]
```

## 运行时优化

### 1. 缓存策略
- **前缀缓存**: 48 条目（高频查询）
- **最终查询缓存**: 256 条目
- **短查询缓存**: 128 条目
- **冷词索引**: 512 KiB 页缓存

**优化建议**：
- 根据系统内存动态调整缓存容量
- 实现 LRU-K 或 2Q 缓存策略提升命中率
- 添加缓存预热机制

### 2. Beam Search 优化
当前配置：
- 默认 beam_size = 48
- 单音节：16-32 (快速)
- 2-5音节：48-64 (平衡)
- 6+音节：64-96 (准确)

**性能指标**：
- P50 延迟: < 20ms
- P95 延迟: < 50ms
- P99 延迟: < 100ms

### 3. 内存管理
**当前状态**：
- 引擎进程常驻内存: ~50MB
- 桌面进程: ~30MB
- 词库数据: mmap 只读映射

**优化建议**：
- 实施统一内存预算 (200MB 总限制)
- 压力下自动缩减缓存
- 定期释放未使用的解码缓存

## 启动优化

### 1. 延迟加载
- OCR 模型按需加载
- 符号表惰性初始化
- 翻译服务延迟连接

### 2. 预编译资源
- 词库预烘焙为二进制格式
- 语言模型直接 mmap
- 配置使用快速解析器

### 3. 并行初始化
```rust
// 并行加载多个组件
let (lexicon, lm, config) = rayon::join(
    || load_lexicon(),
    || load_language_model(),
    || load_config(),
);
```

## IPC 优化

### 1. 协议优化
- 使用 bincode 二进制序列化（比 JSON 快 5-10x）
- 变长字段编码节省带宽
- 批量操作减少往返次数

### 2. 管道调优
```rust
// 增加管道缓冲区
const PIPE_BUFFER_SIZE: u32 = 65536;
```

### 3. 取消机制
- 在关键路径检查取消状态
- 避免无效计算浪费 CPU

## 性能监控

### 关键指标
1. **查询延迟**: P50/P95/P99
2. **缓存命中率**: 目标 > 80%
3. **内存使用**: 峰值和平均
4. **启动时间**: 冷启动和热启动

### 监控工具
```bash
# 运行性能分析
python scripts/optimize_startup.py

# 查看实时日志
tail -f %LOCALAPPDATA%\kaixin\logs\engine.log
```

## Benchmark 测试

### 运行基准测试
```bash
cargo bench --package kaixin-core
```

### 关键测试场景
- 单字查询: "ni" -> "你"
- 短词查询: "nihao" -> "你好"
- 长句查询: "nihaoshijie" -> "你好世界"
- 并发查询: 10 并发用户
- 内存压力: 持续 1 小时查询

## 故障恢复

### 错误处理策略
1. **IPC 失败**: 指数退避重试，3次后降级
2. **词库错误**: 使用内置核心词库
3. **缓存失败**: 跳过缓存直接查询
4. **超时**: 返回部分结果

### 降级模式
触发条件：连续 3 次相同错误
降级策略：
- 禁用高级功能（纠错、长句）
- 只保留核心拼音输入
- 30 秒后自动恢复

## 二进制优化

### 体积优化
```bash
# 使用 strip 移除符号
strip target/release/srf_ime_engine.exe

# 可选：UPX 压缩（需测试兼容性）
upx --best target/release/srf_ime_engine.exe
```

### 链接时优化
- 启用 LTO (Link-Time Optimization)
- 移除未使用代码段
- 合并重复字符串

## 性能检查清单

构建前检查：
- [ ] 启用 release 配置
- [ ] 验证 LTO 已启用
- [ ] 检查 codegen-units = 1
- [ ] 移除调试符号

运行时检查：
- [ ] 缓存命中率 > 80%
- [ ] P95 延迟 < 50ms
- [ ] 内存使用 < 200MB
- [ ] 无内存泄漏

部署前检查：
- [ ] 运行完整 benchmark
- [ ] 压力测试 1 小时
- [ ] 冷启动时间 < 500ms
- [ ] 二进制体积合理

## 未来优化方向

### 短期（1-3个月）
- [ ] 实现 SIMD 加速拼音匹配
- [ ] 优化语言模型查询（使用更快的哈希表）
- [ ] 减少字符串分配（使用 SmallString）

### 中期（3-6个月）
- [ ] 多线程解码（Rayon 并行化）
- [ ] GPU 加速候选排序
- [ ] 增量更新词库（无需重启）

### 长期（6-12个月）
- [ ] 神经网络语言模型
- [ ] 自适应学习系统
- [ ] 云同步用户词库

## 参考资料

- [Rust 性能手册](https://nnethercote.github.io/perf-book/)
- [Windows 性能分析](https://docs.microsoft.com/windows/performance/)
- [输入法性能最佳实践](docs/performance-best-practices.md)
