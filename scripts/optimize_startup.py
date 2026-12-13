#!/usr/bin/env python3
"""
开心输入法 - 启动优化分析工具
分析引擎启动时间和内存占用，提供优化建议
"""

import json
import re
import statistics
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path
from typing import List, Dict, Any


@dataclass
class StartupMetric:
    """启动性能指标"""
    process_name: str
    startup_time_ms: float
    memory_mb: float
    dll_count: int
    thread_count: int


class StartupAnalyzer:
    def __init__(self, repo_root: Path):
        self.repo_root = repo_root
        self.target_dir = repo_root / "pinyin-ime" / "target" / "release"
        self.results: List[StartupMetric] = []

    def analyze_binary_dependencies(self, binary: Path) -> Dict[str, Any]:
        """分析二进制文件的依赖项"""
        try:
            # 使用 dumpbin 分析 DLL 依赖（Windows）
            result = subprocess.run(
                ["dumpbin", "/DEPENDENTS", str(binary)],
                capture_output=True,
                text=True,
                timeout=10
            )

            if result.returncode == 0:
                dll_pattern = re.compile(r'^\s+(\S+\.dll)', re.IGNORECASE | re.MULTILINE)
                dlls = dll_pattern.findall(result.stdout)
                return {
                    "dll_count": len(dlls),
                    "dlls": dlls
                }
        except (subprocess.TimeoutExpired, FileNotFoundError):
            pass

        return {"dll_count": 0, "dlls": []}

    def measure_cold_start(self, binary: Path, iterations: int = 5) -> List[float]:
        """测量冷启动时间"""
        times = []

        for i in range(iterations):
            # 清理缓存（Windows）
            try:
                subprocess.run(["powershell", "-Command",
                               "Clear-RecycleBin -Force; [System.GC]::Collect()"],
                              capture_output=True, timeout=5)
            except:
                pass

            # 测量启动时间
            start = time.perf_counter()
            try:
                result = subprocess.run(
                    [str(binary), "--help"],
                    capture_output=True,
                    timeout=10
                )
                if result.returncode == 0 or result.returncode == 1:  # --help 可能返回 1
                    elapsed = (time.perf_counter() - start) * 1000  # 转换为毫秒
                    times.append(elapsed)
            except subprocess.TimeoutExpired:
                print(f"  警告: {binary.name} 启动超时")

        return times

    def analyze_all_binaries(self):
        """分析所有构建的二进制文件"""
        binaries = [
            "srf_ime_engine.exe",
            "srf_ime_desktop.exe",
            "srf_ime_settings.exe"
        ]

        print("=== 开心输入法启动性能分析 ===\n")

        for binary_name in binaries:
            binary_path = self.target_dir / binary_name

            if not binary_path.exists():
                print(f"跳过 {binary_name}: 文件不存在")
                continue

            print(f"分析 {binary_name}...")

            # 分析依赖
            deps = self.analyze_binary_dependencies(binary_path)

            # 测量启动时间
            print(f"  测量启动时间（5次迭代）...")
            startup_times = self.measure_cold_start(binary_path)

            if startup_times:
                avg_time = statistics.mean(startup_times)
                p95_time = sorted(startup_times)[int(len(startup_times) * 0.95)]

                # 获取文件大小
                size_mb = binary_path.stat().st_size / (1024 * 1024)

                metric = StartupMetric(
                    process_name=binary_name,
                    startup_time_ms=avg_time,
                    memory_mb=size_mb,
                    dll_count=deps["dll_count"],
                    thread_count=0  # 需要运行时分析
                )

                self.results.append(metric)

                print(f"  ✓ 平均启动时间: {avg_time:.2f} ms")
                print(f"  ✓ P95 启动时间: {p95_time:.2f} ms")
                print(f"  ✓ 二进制大小: {size_mb:.2f} MB")
                print(f"  ✓ DLL 依赖数: {deps['dll_count']}")

            print()

    def generate_report(self) -> Dict[str, Any]:
        """生成优化建议报告"""
        report = {
            "timestamp": time.strftime("%Y-%m-%d %H:%M:%S"),
            "metrics": [],
            "recommendations": []
        }

        for metric in self.results:
            report["metrics"].append({
                "process": metric.process_name,
                "startup_ms": round(metric.startup_time_ms, 2),
                "size_mb": round(metric.memory_mb, 2),
                "dll_count": metric.dll_count
            })

            # 生成优化建议
            if metric.startup_time_ms > 500:
                report["recommendations"].append({
                    "process": metric.process_name,
                    "type": "startup_time",
                    "message": f"启动时间 {metric.startup_time_ms:.0f}ms 较慢，建议启用延迟加载"
                })

            if metric.dll_count > 50:
                report["recommendations"].append({
                    "process": metric.process_name,
                    "type": "dependency",
                    "message": f"依赖 {metric.dll_count} 个 DLL，建议减少动态依赖或静态链接"
                })

            if metric.memory_mb > 10:
                report["recommendations"].append({
                    "process": metric.process_name,
                    "type": "binary_size",
                    "message": f"二进制文件 {metric.memory_mb:.1f}MB，建议启用 strip 或 UPX 压缩"
                })

        return report

    def save_report(self, output_path: Path):
        """保存报告到文件"""
        report = self.generate_report()

        with open(output_path, 'w', encoding='utf-8') as f:
            json.dump(report, f, indent=2, ensure_ascii=False)

        print(f"\n报告已保存: {output_path}")

        # 打印摘要
        print("\n=== 优化建议摘要 ===")
        if report["recommendations"]:
            for rec in report["recommendations"]:
                print(f"• [{rec['process']}] {rec['message']}")
        else:
            print("✓ 未发现明显性能问题")


def main():
    repo_root = Path(__file__).parent.parent
    analyzer = StartupAnalyzer(repo_root)

    analyzer.analyze_all_binaries()

    output_path = repo_root / "docs" / "startup_analysis.json"
    output_path.parent.mkdir(exist_ok=True)
    analyzer.save_report(output_path)


if __name__ == "__main__":
    main()
