#!/usr/bin/env python3
from __future__ import annotations

import argparse
import sqlite3
from pathlib import Path


def read_rows(path: Path) -> list[tuple[str, str, str, str]]:
    rows: list[tuple[str, str, str, str]] = []
    seen: set[str] = set()
    for line_no, raw in enumerate(path.read_text(encoding="utf-8-sig").splitlines(), 1):
        if not raw.strip() or raw.startswith("#"):
            continue
        fields = raw.split("\t")
        if len(fields) != 4 or any(not field for field in fields):
            raise ValueError(f"{path}:{line_no}: expected four non-empty TSV fields")
        case_id, category, input_text, expected = fields
        if case_id in seen:
            raise ValueError(f"{path}:{line_no}: duplicate case_id {case_id!r}")
        seen.add(case_id)
        rows.append((case_id, category, input_text, expected))
    if not rows:
        raise ValueError(f"{path}: empty test corpus")
    return rows


def main() -> int:
    repo = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description="Build input smoke cases from audited TSV")
    parser.add_argument("--source", type=Path, default=repo / "tests" / "category_ranking_cases.tsv")
    parser.add_argument("--output", type=Path, default=repo / "tests" / "input_cases.sqlite")
    parser.add_argument("--category", help="Only generate the selected test group")
    parser.add_argument("--all", action="store_true", help="Rebuild the three published databases")
    args = parser.parse_args()

    if args.all:
        if args.category or args.output != repo / "tests/input_cases.sqlite" or args.source != repo / "tests/category_ranking_cases.tsv":
            parser.error("--all cannot be combined with a custom category, output or source")
        generate(args.source, args.output, None)
        generate(args.source, repo / "tests/mixed_pinyin_cases.sqlite", "mixed")
        generate(repo / "tests/guide_cases.tsv", repo / "tests/guide_cases.sqlite", None)
    else:
        generate(args.source, args.output, args.category)
    return 0


def generate(source: Path, output: Path, category: str | None) -> None:
    rows = read_rows(source)
    if category:
        rows = [r for r in rows if r[1] == category]
        if not rows:
            raise ValueError(f"No cases for {category}")
    output.parent.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(output) as connection:
        connection.executescript(
            """
            DROP TABLE IF EXISTS cases;
            DROP TABLE IF EXISTS case_metadata;
            CREATE TABLE cases (
                sort_order INTEGER NOT NULL,
                case_id TEXT PRIMARY KEY,
                category TEXT NOT NULL,
                input TEXT NOT NULL,
                expected TEXT NOT NULL
            );
            CREATE TABLE case_metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            """
        )
        connection.executemany(
            "INSERT INTO cases(sort_order, case_id, category, input, expected) VALUES (?, ?, ?, ?, ?)",
            ((index, *row) for index, row in enumerate(rows)),
        )
        connection.executemany(
            "INSERT INTO case_metadata(key, value) VALUES (?, ?)",
            [
                ("source", source.name),
                ("generator", "scripts/build_input_cases_sqlite.py"),
                ("schema", "cases(sort_order, case_id, category, input, expected)"),
            ],
        )
    print(f"wrote {len(rows)} audited input cases to {output}")


if __name__ == "__main__":
    raise SystemExit(main())
