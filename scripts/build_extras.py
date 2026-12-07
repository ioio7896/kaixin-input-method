"""Compatibility entry point delegating skin checks and log collection to cargo xtask."""

from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    if len(sys.argv) == 2 and sys.argv[1] == "skins":
        return subprocess.call(["cargo", "xtask", "check-skins"], cwd=ROOT)
    if len(sys.argv) == 2 and sys.argv[1] == "logs":
        return subprocess.call(["cargo", "xtask", "collect-logs"], cwd=ROOT)
    print("usage: build_extras.py <skins|logs>", file=sys.stderr)
    return 2


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except KeyboardInterrupt:
        raise SystemExit(130) from None
