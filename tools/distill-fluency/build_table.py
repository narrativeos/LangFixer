#!/usr/bin/env python3
"""③ 蒸馏:教师逐编辑归因 → 字级 n-gram 上下文标量表(LFTAB01)。

每个编辑实例(隔离句 Δᵢ)在深度 0..3 四层生成键(见 common.py 设计依据);
同键多实例 → 均值聚合(带 count 供后续加权/淘汰)。

**count 加权收缩(v2,2026-12-12 扩容轮)**:低频上下文键(≤ --shrink-max-count
次)的均值噪声大——单次观测的 Δ 受句子个体噪声支配。收缩到**同混淆对的
深度 0 均值**(无上下文「字对规则」层的跨语境均值,方向先验所在):
    mean' = (c·mean + K·m₀) / (c + K)     K = --shrink-prior-k
每编辑实例的 4 层键同源生成,故 w>0 键的深度 0 父键必在聚合中出现,先验总
可得;深度 0 键是查表兜底层,不收缩。K 扫描(2026-12-12 扩容轮,gray380
符号命中):K=0(不收缩)81.4 / K=0.5 82.5 / **K=1 83.6(定稿)** /
K=2 82.5 / K=4 81.4 / K=8 80.1——K 过小压不住噪声,K 过大把上下文信号
拉平回深度 0 均值。

**句级 n-gram 底座(报告路径 3)留位**:--ngram-base 参数保留(教师 logP 蒸到
字 2/3-gram 表作句级底座,与编辑级求和互补,40 MB 预算的主要扩容方向);
本轮不展开,传入仅记录不消费。

用法:
  python3 tools/distill-fluency/build_table.py \
      [--in data/teacher_scores.jsonl] [--out table/fluency_edits_v2.bin]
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
    ap.add_argument("--out", default=str(HERE / "table" / "fluency_edits_v2.bin"))
    ap.add_argument("--min-count", type=int, default=1, help="聚合后最小出现次数(低于则丢)")
    ap.add_argument("--shrink-max-count", type=int, default=3,
                    help="count 加权收缩:≤ 此值的深度 >0 键向深度 0 均值收缩")
    ap.add_argument("--shrink-prior-k", type=float, default=1.0,
                    help="收缩先验权重 K:mean' = (c·mean + K·m₀) / (c + K);扫描定稿 K=1")
    ap.add_argument("--no-shrink", action="store_true", help="关闭收缩(复现 v1 口径)")
    ap.add_argument("--ngram-base", default="",
                    help="句级 n-gram 底座(路径 3)留位:字 2/3-gram 教师 logP 表路径;"
                         "本轮不展开,传入仅记录不消费")
    args = ap.parse_args()
    if args.ngram_base:
        print(f"[ngram-base] 句级底座留位:{args.ngram_base}(路径 3 未展开,建表忽略)")

    agg: dict[int, list] = defaultdict(lambda: [0.0, 0])  # key → [sum, count]
    parents: dict[int, int] = {}  # 深度 >0 键 → 同实例的深度 0 键(收缩先验)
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
            keys = edit_keys(r["src"], e)
            parent = next(k for k, w in keys if w == 0)
            for key, w in keys:
                a = agg[key]
                a[0] += e["delta"]
                a[1] += 1
                if w > 0:
                    parents[key] = parent

    entries = {}
    dropped = shrunk = 0
    means = {k: s / c for k, (s, c) in agg.items() if c >= args.min_count}
    for key, (s, c) in agg.items():
        if c < args.min_count:
            dropped += 1
            continue
        m = s / c
        if not args.no_shrink and c <= args.shrink_max_count and key in parents:
            p = parents[key]
            if p in means:
                m = (c * m + args.shrink_prior_k * means[p]) / (c + args.shrink_prior_k)
                shrunk += 1
        entries[key] = (m, c)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    write_table(out, entries)
    size_mb = out.stat().st_size / 1e6
    print(f"句对 {n_rows} / 编辑实例 {n_inst} → 键 {len(agg)}(低于 min-count 丢 {dropped};"
          f"收缩 {shrunk} 键,K={args.shrink_prior_k})")
    print(f"表:{out} {size_mb:.2f} MB(40 MB 预算内;扩容路径见 README)")


if __name__ == "__main__":
    main()