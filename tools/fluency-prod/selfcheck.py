#!/usr/bin/env python3
"""⑤ fluency 通道生产启用自检:gray380 + CSCDNS 1500 指标 vs A/B 结论卡。

验收口径(2026-12-12 生产启用定案):gray380 符号命中 ~89%、纯查分定案 ~86%。
结论卡:tools/rerank-vs-fluency/RESULTS.md(gray380 89.1/87.2、CSCDNS 89.0/86.4)。

口径零重造:句对构造 / 打分 / 判定全部 import——
- 句对:rerank-vs-fluency/ab_eval.py 的 build_gray380_pairs(与 A/B 同一 366 对);
- 打分:ngram-trial/score_pairs.py 的 score_text(与 ⑤ FluencyScorer 同协议:
  echo + logprobs,整句 logP 求和);
- 判定:ab_eval 的 verdict / arm_stats(与 fluency.rs 三态一致,margin 1.0 nat)。

数据集:
- CSCDNS 1500:tools/ngram-trial/cscdns_scored_sum.json 已打分缓存,**离线**指标;
- gray380 366:网关现跑(Qwen4-35B-A3B,每对 2 次前向;429/503 重试 30 次)。

用法:
  python3 tools/fluency-prod/selfcheck.py [--workers 4] [--gray380 PATH] [--skip-live]
      [--tolerance 3]   # 结论卡容差(百分点)

退出码:0 = 全部对齐结论卡(容差内);1 = 有偏离(打印差距)。
"""
import argparse
import argparse
import json
import os
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools" / "ngram-trial"))
sys.path.insert(0, str(REPO / "tools" / "rerank-vs-fluency"))
from ab_eval import (  # 口径零重造
    GRAY380_DEFAULT,
    MARGIN,
    arm_stats,
    build_gray380_pairs,
    fluency_score,
    load_endpoint,
    timed,
)

# 结论卡数字(tools/rerank-vs-fluency/RESULTS.md 指标表)
CARD = {
    "cscdns": {"sign_hit": 89.0, "decide": 86.4, "review": 2.6},
    "gray380": {"sign_hit": 89.1, "decide": 87.2, "review": 1.9},
}


def metrics(results):
    s = arm_stats(results, MARGIN)
    return {
        "n": s["n"],
        "sign_hit": round(s["sign_hit"] * 100, 1),
        "decide": round(s["decide_rate"] * 100, 1),
        "review": round(s["review_rate"] * 100, 1),
        "decide_correct": round(s["decide_correct"] * 100, 1),
    }


def check(name, m, tol):
    ok = True
    for k in ("sign_hit", "decide"):
        d = m[k] - CARD[name][k]
        flag = "✓" if abs(d) <= tol else "✗"
        if abs(d) > tol:
            ok = False
        print(f"  {k:>10}: {m[k]:6.1f}%  结论卡 {CARD[name][k]:5.1f}%  Δ{d:+5.1f}pp {flag}")
    return ok


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--gray380", default=GRAY380_DEFAULT)
    ap.add_argument("--skip-live", action="store_true", help="只跑 CSCDNS 离线指标")
    ap.add_argument("--tolerance", type=float, default=3.0)
    ap.add_argument("--base-url", default="http://192.168.1.130:4000/v1")
    ap.add_argument("--api-key", default="")
    args = ap.parse_args()

    all_ok = True

    # ① CSCDNS 1500(已打分缓存,离线)
    print("== CSCDNS 1500(缓存离线指标)==")
    cached = json.loads((REPO / "tools/ngram-trial/cscdns_scored_sum.json").read_text())
    rs = [{"delta": r["delta"]} for r in cached]
    m = metrics(rs)
    print(f"  n={m['n']}  剔错(原文更顺) {100 - m['decide'] - m['review']:.1f}%")
    all_ok &= check("cscdns", m, args.tolerance)

    if args.skip_live:
        return 0 if all_ok else 1

    # ② gray380(网关现跑)
    print("\n== gray380 366(网关现跑,fluency PPL 差分 @ 1.0 nat)==")
    base_url, api_key = load_endpoint(args)
    pairs, skipped = build_gray380_pairs(args.gray380, 0)
    print(f"  句对 {len(pairs)} 对(剔除:{skipped})")

    def run(p):
        a = fluency_score(base_url, api_key, p["src"])
        b = fluency_score(base_url, api_key, p["fixed"])
        return {"delta": b - a}

    rs, dt = timed(lambda p: run(p), pairs, args.workers)
    print(f"  吞吐 {len(pairs) / dt:.1f} 句对/秒({2 * len(pairs) / dt:.1f} 前向/秒,{args.workers} workers)")
    m = metrics(rs)
    print(f"  n={m['n']}  剔错(原文更顺) {100 - m['decide'] - m['review']:.1f}%")
    all_ok &= check("gray380", m, args.tolerance)
    print(f"\n{'PASS' if all_ok else 'FAIL'}:与 A/B 结论卡对齐(容差 ±{args.tolerance}pp)")
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())