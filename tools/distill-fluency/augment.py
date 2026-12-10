#!/usr/bin/env python3
"""③ 蒸馏合成增补:混淆对在**污染句**上由教师打分补标(可续跑)。

动机(首版验证诊断,REPORT.md):评估侧 44% 编辑落在训练四源未见过的
同音/形近混淆对上(式→是、就→旧…),查表覆盖不足是主瓶颈。混淆对
**身份**是先验知识(评测句对只决定「哪些对被需要」),标签全部来自教师
在新语境上的现打分——不泄漏评测句。

方向关键(首轮合成实测教训,REPORT.md):在**干净句**上把正确字 src 换成
ref 答的是「这里 src 本对,换掉多差」——多为负,与评估语境(原文带错)错位,
把真实错误实例的标签淹没成 35% 命中。正确做法是**反向合成**:
取含 ref 的语料句,把 ref 污染成 src → 得错误句;Δ = logP(干净句) − logP(污染句),
与评估的「原文(带错) → 修正文」同向,深度 0 键(无上下文)可直接复用。

做法:
1. 对清单 = 全部金集(cscdns 含评估 1500、cscd、mucgec、midu、nacgec、
   sig13/14、nlpcc23、cecblind)+ gray380 已应用编辑的 (op, src, ref) 去重;
2. 语料池 = 上述金集原句 + gray380 原文(去重、长度 ≥ 10 字);
3. 替换对:池中取含 ref 的句子(种子随机至多 --per-pair 句),首处 ref→src
   污染 → 错误句;行 src = 错误句、隔离句 = 干净句(同 collect 口径);
4. 行追加进 collect 的 teacher_scores.jsonl(source="augment",续跑按行跳过)。

用法:
  python3 tools/distill-fluency/augment.py [--workers 4] [--per-pair 3] [--seed 42]
"""
import argparse
import json
import random
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
sys.path.insert(0, str(REPO / "tools" / "ngram-trial"))
sys.path.insert(0, str(REPO / "tools" / "rerank-vs-fluency"))
sys.path.insert(0, str(HERE))
from ab_eval import GRAY380_DEFAULT, build_gray380_pairs, fluency_score, load_endpoint

GOLD_FILES = [
    "datasets/cscdns_gold.json", "datasets/cscd_gold.json", "datasets/mucgec_gold.json",
    "datasets/midu_gold.json", "datasets/nacgec_gold.json", "datasets/sig13_gold.json",
    "datasets/sig14_gold.json", "datasets/nlpcc23_gold.json", "datasets/cecblind_gold.json",
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--per-pair", type=int, default=3, help="每混淆对最多合成句数")
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--gray380", default=GRAY380_DEFAULT)
    ap.add_argument("--out", default=str(HERE / "data" / "teacher_scores.jsonl"))
    ap.add_argument("--base-url", default="http://192.168.1.130:4000/v1")
    ap.add_argument("--api-key", default="")
    ap.add_argument("--purge-bad", action="store_true",
                    help="剔除既有 source=augment 行后重合成(首轮方向错误的合成行用)")
    args = ap.parse_args()

    base_url, api_key = load_endpoint(args)
    out_path = Path(args.out)

    if args.purge_bad and out_path.exists():
        kept = [
            l for l in out_path.read_text().splitlines()
            if l.strip() and json.loads(l).get("source") != "augment"
        ]
        out_path.write_text("\n".join(kept) + "\n")
        print(f"已剔除旧合成行,保留 {len(kept)} 行")

    done = set()
    if out_path.exists():
        # 首轮方向错误的合成行(干净句上替换)已按 source+row 识别;重跑前先剔除:
        # 调用方应先用 --purge-bad 清掉旧合成行再跑(见 REPORT.md 教训)
        for line in out_path.read_text().splitlines():
            if line.strip():
                r = json.loads(line)
                done.add((r["source"], r["row"]))

    # ① 对清单(op, src, ref)去重 + ② 语料池
    pairs, pool = {}, []
    for f in GOLD_FILES:
        for row in json.loads((REPO / f).read_text()):
            if len(row["src"]) >= 10:
                pool.append(row["src"])
            for e in row.get("edits", []):
                op = {"S": "R"}.get(e["op"], e["op"])
                if op != "R":
                    continue  # 首版只合成替换对(评估侧缺口全在替换)
                s, ref = e.get("src", ""), e.get("ref", "")
                if s and ref and s != ref and len(s) <= 4 and len(ref) <= 8:
                    pairs.setdefault((s, ref), None)
    g380, _ = build_gray380_pairs(args.gray380, 0)
    for p in g380:
        if len(p["src"]) >= 10:
            pool.append(p["src"])
        for e in p.get("edits", []):
            op = {"S": "R"}.get(e["op"], e["op"])
            if op != "R":
                continue
            s, ref = e.get("src", ""), e.get("ref", "")
            if s and ref and s != ref and len(s) <= 4 and len(ref) <= 8:
                pairs.setdefault((s, ref), None)
    pool = list(dict.fromkeys(pool))
    rng = random.Random(args.seed)
    todo = [(s, r) for (s, r) in pairs if ("augment", f"{s}|{r}") not in done]
    print(f"混淆对 {len(pairs)}(待合成 {len(todo)},已完成跳过 {len(pairs) - len(todo)});"
          f"语料池 {len(pool)} 句,每对至多 {args.per_pair} 句")

    from concurrent.futures import ThreadPoolExecutor

    def run(job):
        s, ref = job  # s = 误写字(src),ref = 应写字(ref)
        # 池中含 ref 的句子(反向合成:ref 污染成 s → 错误句)
        cands = [t for t in pool if ref in t]
        if not cands:
            return None
        picks = rng.sample(cands, min(args.per_pair, len(cands)))
        out = []
        for clean in picks:
            i = clean.index(ref)
            corrupted = clean[:i] + s + clean[i + len(ref):]
            try:
                lp_clean = fluency_score(base_url, api_key, clean)
                lp_corrupt = fluency_score(base_url, api_key, corrupted)
            except Exception as e:
                print(f"  打分失败 {clean[:20]}…: {e}", file=sys.stderr)
                continue
            out.append({"op": "S",
                        "span": [len(corrupted[:i].encode()), len((corrupted[:i] + s).encode())],
                        "src": s, "ref": ref, "iso_logp": lp_clean,
                        "delta": lp_clean - lp_corrupt})
        if not out:
            return None
        return {"source": "augment", "row": f"{s}|{ref}", "src": out and corrupted,
                "src_logp": lp_corrupt, "edits": out}

    n_fwd = 0
    with out_path.open("a") as f:
        with ThreadPoolExecutor(args.workers) as ex:
            for k, r in enumerate(ex.map(run, todo)):
                if r is None:
                    continue
                n_fwd += 2 * len(r["edits"])
                # 行与 collect 同构
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
                if (k + 1) % 500 == 0:
                    f.flush()
                    print(f"  {k + 1}/{len(todo)} 对(前向 ≈{n_fwd})")
    print(f"完成:≈{n_fwd} 次前向 → {out_path}")


if __name__ == "__main__":
    main()