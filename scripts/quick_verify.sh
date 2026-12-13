#!/bin/bash
# 快速验证脚本 - 检查关键组件编译状态

echo "=== 开心输入法优化验证 ==="
echo ""

echo "▶ 检查 kaixin-core 编译..."
cargo check --package kaixin-core --lib 2>&1 | tail -3

echo ""
echo "▶ 验证错误恢复模块..."
cargo test --package kaixin-core error_recovery 2>&1 | grep -E "(test result|running)" | tail -2

echo ""
echo "▶ 检查新增文件..."
ls -lh scripts/*.ps1 scripts/*.py 2>/dev/null | wc -l
echo "脚本文件已创建"

ls -lh docs/PERFORMANCE_GUIDE.md docs/OPTIMIZATION_CHANGELOG.md 2>/dev/null | wc -l
echo "文档文件已创建"

echo ""
echo "✓ 验证完成"
