import unittest
from input_benchmark_report import percentiles
from build_input_cases_sqlite import read_rows
from pathlib import Path


class BenchmarkContractTests(unittest.TestCase):
    def test_tail_latency_keeps_outlier_and_rejects_empty_samples(self):
        metric = percentiles([100.0] * 99 + [9000.0])
        self.assertEqual(metric["p95_us"], 100.0)
        self.assertEqual(metric["max_us"], 9000.0)
        with self.assertRaises(ValueError):
            percentiles([])

    def test_corpus_keeps_all_required_groups_and_distinct_cases(self):
        rows = read_rows(Path(__file__).resolve().parents[1] / "tests/category_ranking_cases.tsv")
        groups = {row[1] for row in rows}
        self.assertEqual(groups, {"daily", "office", "professional", "mixed", "correction"})
        self.assertGreaterEqual(len(rows), 300)
        self.assertTrue(all(sum(row[1] == group for row in rows) >= 50 for group in groups))


    def test_published_case_databases_match_tsv(self):
        import sqlite3
        tests = Path(__file__).resolve().parents[1] / "tests"
        for db, source, group in (
            ("input_cases", "category_ranking_cases", None),
            ("mixed_pinyin_cases", "category_ranking_cases", "mixed"),
            ("guide_cases", "guide_cases", None),
        ):
            rows = read_rows(tests / (source + ".tsv"))
            expected = [r for r in rows if not group or r[1] == group]
            path = tests / (db + ".sqlite")
            self.assertGreater(path.stat().st_size, 0)
            conn = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)
            try:
                self.assertEqual(conn.execute("SELECT case_id, category, input, expected FROM cases ORDER BY sort_order").fetchall(), expected)
            finally:
                conn.close()

if __name__ == "__main__":
    unittest.main()
