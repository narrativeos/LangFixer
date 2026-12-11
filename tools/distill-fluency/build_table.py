#!/usr/bin/env python3
"""③ 蒸馏:教师逐编辑归因 → 字级 n-gram 上下文标量表(LFTAB01)。

每个编辑实例(隔离句 Δᵢ)在深度 0..3 四层生成键(见 common.py 设计依据);
同键多实例 → 均值聚合(带 count 供后续加权/淘汰)。

用法:
  python3 tools/distill-fluency/build_table.py \
      [--in data/teacher_scores.jsonl] [--out table/fluency_edits_v1.bin]
"""
import argparse
import json
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from common import MAX_DEPTH, edit_keys, write_table


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--in", dest="inp", default=str(HERE / "data" / "teacher_scores.jsonl"))
    ap.add_argument("--out", default=str(HERE / "table" / "fluency_edits_v1.bin"))
    ap.add_argument("--min-count", type=int, default=1, help="聚合后最小出现次数(低于则丢)")
    args = ap.parse_args()

    agg: dict[int, list] = defaultdict(lambda: [0.0, 0])  # key → [sum, count]
    n_inst = n_rows = 0
    for line in Path(args.inp).read_text().splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if "edits" not in r:
            continue
        n_rows += 1
        for e in r["edits"]:
            n_inst += 1
            for key, _w in edit_keys(r["src"], e):
                a = agg[key]
                a[0] += e["delta"]
                a[1] += 1

    entries = {}
    dropped = 0
    for key, (s, c) in agg.items():
        if c < args.min_count:
            dropped += 1
            continue
        entries[key] = (s / c, c)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    write_table(out, entries)
    size_mb = out.stat().st_size / 1e6
    print(f"句对 {n_rows} / 编辑实例 {n_inst} → 键 {len(agg)}(低于 min-count 丢 {dropped})")
    print(f"表:{out} {size_mb:.2f} MB(40 MB 预算内;扩容路径见 README)")


if __name__ == "__main__":
    main()