#!/usr/bin/env python3
"""
集成测试脚本 - 验证所有优化后的功能
"""

import subprocess
import sys
import time
from pathlib import Path


def run_command(cmd, description):
    """运行命令并输出结果"""
    print(f"\n{'='*60}")
    print(f"▶ {description}")
    print(f"{'='*60}")

    start = time.time()
    result = subprocess.run(cmd, shell=True, capture_output=True, text=True)
    elapsed = time.time() - start

    if result.returncode == 0:
        print(f"✓ 成功 ({elapsed:.2f}秒)")
        if result.stdout:
            print(result.stdout[:500])  # 只显示前500字符
        return True
    else:
        print(f"✗ 失败 ({elapsed:.2f}秒)")
        if result.stderr:
            print(f"错误: {result.stderr[:500]}")
        return False


def main():
    repo_root = Path(__file__).parent.parent
    print(f"工作目录: {repo_root}")

    tests = [
        ("cargo check --workspace", "检查代码编译"),
        ("cargo test --package kaixin-core --lib error_recovery", "测试错误恢复模块"),
        ("cargo test --package kaixin-core --lib memory_budget", "测试内存预算管理"),
        ("cargo clippy --workspace -- -D warnings", "代码质量检查"),
        ("cargo fmt --check", "代码格式检查"),
    ]

    passed = 0
    failed = 0

    for cmd, desc in tests:
        if run_command(cmd, desc):
            passed += 1
        else:
            failed += 1

    print(f"\n{'='*60}")
    print(f"测试总结")
    print(f"{'='*60}")
    print(f"通过: {passed}")
    print(f"失败: {failed}")
    print(f"总计: {passed + failed}")

    if failed > 0:
        print("\n⚠ 部分测试失败，请检查错误信息")
        sys.exit(1)
    else:
        print("\n✓ 所有测试通过！")
        sys.exit(0)


if __name__ == "__main__":
    main()
