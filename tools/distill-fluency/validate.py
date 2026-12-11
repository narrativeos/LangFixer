#!/usr/bin/env python3
"""③ 蒸馏标量表验证:表查分 vs 教师打分(CSCDNS 1500 + gray380 366)。

教师标签两侧**全离线**:
- CSCDNS 1500:tools/ngram-trial/cscdns_scored_sum.json 已打分缓存(整句 Δ);
- gray380 366:tools/rerank-vs-fluency/results/ab_results.json 的 gray380_detail
  (A 臂 delta_a,整句 Δ);句对构造/编辑清单复用 ab_eval.build_gray380_pairs。

指标口径与 A/B 结论卡一致(margin 1.0 nat 三分):
- 符号命中率:Δ̂ 与教师 Δ 同号(含 0 记不中)——目标 ≥ 85%(教师 89% 留容差);
- 纯查分定案率:|Δ̂| ≥ 1.0 ——目标 ≥ 80%(教师 86% 留容差);
- 定案正确率 / 复查率 / 剔错率对照上报。

用法:
  python3 tools/distill-fluency/validate.py \
      [--table table/fluency_edits_v1.bin] [--gray380 PATH] [--ab-results PATH]
退出码:0 = 双目标达标;1 = 未达(打印差距与缺什么)。
"""
import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
sys.path.insert(0, str(REPO / "tools" / "ngram-trial"))
sys.path.insert(0, str(REPO / "tools" / "rerank-vs-fluency"))
sys.path.insert(0, str(HERE))
from ab_eval import GRAY380_DEFAULT, MARGIN, build_gray380_pairs
from common import edit_keys, predict, read_table


def eval_set_cscdns():
    """(src, teacher Δ, edits)——edits 从 cscdns_gold 按 src 回查。"""
    cache = json.loads((REPO / "tools/ngram-trial/cscdns_scored_sum.json").read_text())
    gold = {r["src"]: r for r in json.loads((REPO / "datasets/cscdns_gold.json").read_text())}
    out = []
    for r in cache:
        g = gold.get(r["src"])
        out.append({"src": r["src"], "teacher": r["delta"], "edits": g["edits"] if g else []})
    return out


def eval_set_gray380(path, ab_results):
    """(src, teacher delta_a, edits)——detail 与现构句对按 id 对齐。"""
    detail = {d["id"]: d for d in json.loads(Path(ab_results).read_text())["gray380_detail"]}
    pairs, _ = build_gray380_pairs(path, 0)
    out = []
    for p in pairs:
        d = detail.get(p["id"])
        if not d:
            continue
        out.append({"src": p["src"], "teacher": d["delta_a"], "edits": p.get("edits", [])})
    return out


def stats(pairs):
    n = len(pairs)
    hit = dec = dec_ok = rev = 0
    n_edits = n_found = 0
    for p in pairs:
        t, ph = p["teacher"], p["pred"]
        hit += int(ph != 0 and (ph > 0) == (t > 0))
        n_edits += len(p["edits"])
        n_found += p["found"]
        if abs(ph) >= MARGIN:
            dec += 1
            dec_ok += int((ph > 0) == (t > 0))
        elif ph != 0:
            rev += 1
    return {
        "n": n,
        "sign_hit": 100 * hit / n if n else 0,
        "decide": 100 * dec / n if n else 0,
        "decide_ok": 100 * dec_ok / dec if dec else 0,
        "review": 100 * rev / n if n else 0,
        "edit_coverage": 100 * n_found / n_edits if n_edits else 0,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--table", default=str(HERE / "table" / "fluency_edits_v2.bin"))
    ap.add_argument("--gray380", default=GRAY380_DEFAULT)
    ap.add_argument("--ab-results", default=str(REPO / "tools/rerank-vs-fluency/results/ab_results.json"))
    ap.add_argument("--min-abs-decide", type=float, default=MARGIN)
    args = ap.parse_args()

    table = read_table(args.table)
    print(f"表:{args.table} 条目 {len(table)}")

    all_ok = True
    for name, pairs in (("CSCDNS 1500", eval_set_cscdns()), ("gray380 366", eval_set_gray380(args.gray380, args.ab_results))):
        no_edit = 0
        for p in pairs:
            if not p["edits"]:
                no_edit += 1
            # 逐编辑查表(深度 3→0 回退);found 统计表覆盖率(差距诊断用)
            p["found"] = sum(
                1 for e in p["edits"]
                if any(k in table for k, _w in edit_keys(p["src"], e))
            )
            p["pred"] = sum(predict(table, p["src"], e) for e in p["edits"])
        s = stats(pairs)
        ok_sign = s["sign_hit"] >= 85.0
        ok_dec = s["decide"] >= 80.0
        all_ok &= ok_sign and ok_dec
        print(f"\n== {name}(无编辑行 {no_edit})==")
        print(f"  符号命中率 {s['sign_hit']:.1f}%(目标 ≥85){'✓' if ok_sign else '✗'}")
        print(f"  纯查分定案率 {s['decide']:.1f}%(目标 ≥80){'✓' if ok_dec else '✗'}")
        print(f"  定案带正确率 {s['decide_ok']:.1f}%  复查率 {s['review']:.1f}%  编辑查表覆盖 {s['edit_coverage']:.1f}%")
    print(f"\n{'PASS' if all_ok else 'FAIL'}")
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())