"""Rebuild desktop life dictionaries offline from the Android provenance table."""

import csv
import json
from collections import Counter

from lexicon_quality import (
    ROOT,
    canonical_entry,
    character_readings,
    phrase_rejection_reason,
    reading_matches_characters,
    update_category_catalog,
)

LEX = ROOT / "lexicon"
SELECTED = LEX / "zh/life_selected.txt"
EXPANSION = LEX / "zh-ext/category_life_expansion.txt"
SOURCE = ROOT / "data_sources/life/sources.tsv"

# Exact fragments only. Do not remove longer expressions containing them.
FRAGMENTS = set("用户可以 他不着 我还不着 我都不着 觉不着 你不用 就不用 都不用".split())


def desktop_index():
    catalog = json.loads((ROOT / "shared/category_lexicons.json").read_text(encoding="utf-8"))
    enabled = {c["file"] for c in catalog["categories"] if c["default_enabled"]}
    owned, full, initials = set(), Counter(), set()
    for folder in ("core", "zh", "zh-ext"):
        for path in (LEX / folder).glob("*.txt"):
            if path in (SELECTED, EXPANSION):
                continue
            for line in path.read_text(encoding="utf-8-sig").splitlines():
                if not line or line.startswith("#"):
                    continue
                fields = line.split("\t")
                owned.add(fields[0])
                if len(fields) < 3 or (folder == "zh-ext" and path.name not in enabled):
                    continue
                code = fields[1].replace(" ", "")
                full[code] = max(full[code], int(fields[2]))
                initials.add("".join(s[0] for s in fields[1].split()))
    return owned, full, initials


def write_table(path, rows):
    rows.sort(key=lambda row: (-row[2], row[0], row[1]))
    path.write_text(
        f"# 开心输入法生活词库：{len(rows)} 条，来源见 data_sources/life/README.md\n"
        "# amzxyz 和贡献者的万象拼音（CC BY 4.0）及项目编辑数据，桌面版筛选并重新评分。\n"
        + "".join(f"{word}\t{reading}\t{score}\n" for word, reading, score in rows),
        encoding="utf-8",
        newline="\n",
    )


def rebuild():
    owned, full, initials = desktop_index()
    reference = character_readings(ROOT)
    syllables = set((ROOT / "pinyin-ime/data/syllables.txt").read_text(encoding="utf-8").split())
    counts = Counter()
    selected, ordinary = [], []
    with SOURCE.open(encoding="utf-8-sig", newline="") as src:
        for row in csv.DictReader(src, delimiter="\t"):
            word, reading = canonical_entry(row["word"], row["reading"])
            if word in owned:
                counts["already_owned"] += 1
                continue
            if word in FRAGMENTS or phrase_rejection_reason(word):
                counts["fragment"] += 1
                continue
            reading = reading.replace("lue", "lve").replace("nue", "nve")
            if not syllables.issuperset(reading.split()) or not reading_matches_characters(
                word, reading, reference
            ):
                counts["unsupported_reading"] += 1
                continue
            owned.add(word)
            code = reading.replace(" ", "")
            if int(row["priority_line"]):
                score = int(row["score"])
                short = "".join(s[0] for s in reading.split())
                if full[code]:
                    # Preserve common leaders without letting a rare name or
                    # fragment reduce a daily expression to near-zero weight.
                    score = min(score, max(3500, full[code] * 9 // 10))
                if short in initials:
                    score = min(score, 6800)
                selected.append((word, reading, score))
            else:
                # Recompute from the original quality and source weight, before T9 penalties.
                score = 900 + 2 * int(row["quality"]) + min(int(row["upstream_weight"]), 2600) // 4
                ordinary.append((word, reading, min(score, 2400)))
    for _, reading, score in selected:
        code = reading.replace(" ", "")
        full[code] = max(full[code], score)
    expansion = []
    for word, reading, score in ordinary:
        previous = full[reading.replace(" ", "")]
        if previous:
            score = min(score, max(1, previous * 3 // 4))
        expansion.append((word, reading, score))
    write_table(SELECTED, selected)
    write_table(EXPANSION, expansion)
    return dict(counts, selected=len(selected), expansion=len(expansion))


if __name__ == "__main__":
    print(rebuild())
    update_category_catalog()
