#!/usr/bin/env python3
"""A/B 配对评测:fluency PPL 差分(A)vs qwen3-rerank(B)——谁占纠错候选排序位。

目的:定 `qwen3-rerank` 与 gec-core fluency 通道(gec-core/src/fluency.rs)的分工。
背景结论卡见 tools/ngram-trial/README.md(A 臂口径已定:整句 logP 求和、
阈值 1.0 nat 86% 纯查分定案)。

两臂:
- A = fluency PPL 差分:**复用** tools/ngram-trial/score_pairs.py 的 score_text
  (gateway 调 Qwen4-35B-A3B,echo + logprobs,整句 logP 求和)与 apply_edits。
  CSCDNS 1500 对不重跑——直接用 ngram-trial/cscdns_scored_sum.json 的已打分缓存;
- B = qwen3-rerank 对同样句对排序:POST /v1/rerank。两种调用口径:
  单向 fwd = query=原文 时 score(修正)−score(原文);对称 sym = 两个方向
  (query 分别取原文/修正文)差分的均值——消除「documents[0] 与 query 全等」
  带来的偏原文偏差(实测单向口径把 43% 拉到 67%,但仍不敌 A 臂 90%)。
  两口径都上报,对称口径为主判据。

数据:
① CSCDNS 1500 对(cscdns_scored_sum.json,最终证据基线;A 缓存 + B 现跑);
② gray380(jev-gec/eval/gray380.jsonl 同源,两臂都现跑)。
   句对构造:「无法标注」整句行剔除;编辑取 judge_a(LLM 已核)优先、
   gold 兜底,同 span 去重取首、重叠跳过,右到左应用保证偏移有效。

指标:符号命中率 / 等安全线下的 LLM 复查率与查分定案率 / 吞吐(句对·秒)/
两臂一致性(Spearman 相关 + 定案分歧样本分类)。

用法:
  python3 tools/rerank-vs-fluency/ab_eval.py [--limit N] [--workers 4]
      [--gray380 PATH] [--out PATH] [--skip-cscdns]

判定口径(与 gec-core/src/fluency.rs 一致):
  Δ > margin → 定案采纳;0 < Δ ≤ margin → 灰区送 LLM 复查;Δ ≤ 0 → 原文更顺。
B 臂阈值 T* 在 CSCDNS 上校准:取「定案正确率 ≥ A 臂 1.0 nat 定案正确率」
的定案率最大点(等安全线),再套到两个数据集上报复查率。
"""
import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools" / "ngram-trial"))
from score_pairs import score_text  # 复用 A 臂打分口径(整句 logP 求和)

NGRAM_SCORED = REPO / "tools" / "ngram-trial" / "cscdns_scored_sum.json"
GRAY380_DEFAULT = "/Users/futuremeng/github/narrativeos/jev-gec/eval/gray380.jsonl"
FLUENCY_MODEL = "Qwen4-35B-A3B"
RERANK_MODEL = "qwen3-rerank"
MARGIN = 1.0  # nat,fluency.rs DEFAULT_MARGIN(试验校准值)


def load_endpoint(args):
    key = args.api_key or os.environ.get("LANGFIXER_LLM_KEY")
    if not key:
        for p in (REPO / "langfixer-settings.json",
                  Path.home() / "github/narrativeos/LangFixer/langfixer-settings.json"):
            try:
                key = json.loads(p.read_text())["llm"]["api_key"]
                break
            except Exception:
                pass
    if not key:
        raise SystemExit("无网关 key(--api-key / LANGFIXER_LLM_KEY / settings 文件)")
    return args.base_url.rstrip("/"), key


def rerank_pair(base_url, api_key, model, src, fixed):
    """B 臂:返回 (sym, fwd)。fwd = query=原文 的 s(修正)−s(原文);
    sym = 两方向差分均值,消除文档 0 与 query 全等的偏原文偏差。"""
    def once(query, doc_a, doc_b):
        body = json.dumps({"model": model, "query": query,
                           "documents": [doc_a, doc_b]}).encode()
        for attempt in range(30):
            req = urllib.request.Request(
                base_url + "/rerank", data=body,
                headers={"Content-Type": "application/json", "Authorization": "Bearer " + api_key})
            try:
                with urllib.request.urlopen(req, timeout=300) as r:
                    d = json.load(r)
                break
            except urllib.error.HTTPError as e:
                if e.code in (429, 503) and attempt < 29:
                    ra = e.headers.get("Retry-After")
                    time.sleep(float(ra) if ra and ra.replace(".", "").isdigit() else 3.0 * (attempt + 1))
                    continue
                raise
        else:
            raise RuntimeError("unreachable")
        by_idx = {r["index"]: r["relevance_score"] for r in d["results"]}
        if 0 not in by_idx or 1 not in by_idx:
            raise ValueError("rerank 返回缺 index: %r" % d)
        return by_idx[1] - by_idx[0]
    fwd = once(src, src, fixed)
    rev = once(fixed, fixed, src)
    return (fwd - rev) / 2.0, fwd


# ---------- gray380 句对构造 ----------

OPMAP = {"S": "R", "D": "D", "I": "I"}


def gray380_cats(edits):
    kinds = set()
    for e in edits:
        op = e["op"]
        if op == "I":
            kinds.add("insert" if e.get("ref") not in ("", None) else "del")
        elif op in ("S", "R"):
            kinds.add("sub-or-replace")
        elif op == "D":
            kinds.add("delete")
    return sorted(kinds) or ["unknown"]


def build_gray380_pairs(path, limit):
    """返回 (pairs, skipped_counts)。span 为 UTF-8 字节坐标(与 eval_diff_protocol 同口径)。"""
    pairs, skipped = [], {"unlabelable": 0, "no_edit_applied": 0, "identical": 0, "offset_broken": 0}
    for line in Path(path).read_text().splitlines():
        if not line.strip():
            continue
        row = json.loads(line)
        text, gold, ja = row["text"], row["gold"], row.get("judge_a") or []
        if any(e.get("ref") == "无法标注" for e in gold):
            skipped["unlabelable"] += 1
            continue
        # judge_a(LLM 已核)优先,gold 兜底;补齐 src 字段
        src_bytes = text.encode("utf-8")
        edits = []
        for e in (ja if ja else gold):
            a, b = e["span"]
            src = e.get("src")
            if src is None:
                src = src_bytes[a:b].decode("utf-8", "replace")
            edits.append({"op": OPMAP[e["op"]], "span": [a, b], "src": src, "ref": e.get("ref", "")})
        # 同 span 去重取首,重叠跳过,按起点排序
        edits.sort(key=lambda e: (e["span"][0], -(e["span"][1] - e["span"][0])))
        kept, n_skipped = [], 0
        for e in edits:
            a, b = e["span"]
            clash = any(not (b <= ka or a >= kb) for ka, kb, _ in kept)
            if clash:
                n_skipped += 1
                continue
            if src_bytes[a:b].decode("utf-8", "replace") != e["src"]:
                n_skipped += 1
                continue
            kept.append((a, b, e))
        if not kept:
            skipped["no_edit_applied"] += 1
            continue
        # 右到左应用,保证原始偏移始终有效
        data = bytearray(src_bytes)
        for a, b, e in sorted(kept, key=lambda t: -t[0]):
            repl = {"R": e["ref"].encode("utf-8"), "D": b"", "I": e["ref"].encode("utf-8")}[e["op"]]
            data[a:b] = repl
        fixed = data.decode("utf-8")
        if fixed == text:
            skipped["identical"] += 1
            continue
        cats = gray380_cats([e for _, _, e in kept])
        pairs.append({"id": "g%03d" % len(pairs), "src": text, "fixed": fixed,
                      "cats": cats, "n_edits_applied": len(kept), "n_edits_skipped": n_skipped,
                      # 已应用编辑清单(右到左前的原坐标;供逐编辑蒸馏/查表用,
                      # 消费方取 span 时自行右到左换算或按 src 校验)
                      "edits": [e for _, _, e in kept]})
        if limit and len(pairs) >= limit:
            break
    return pairs, skipped


def fluency_score(base_url, api_key, text):
    """score_text 外面再包一层 429/503 重试(网关高负载时 score_pairs 的 10 次不够)。"""
    for attempt in range(30):
        try:
            return score_text(base_url, api_key, FLUENCY_MODEL, text)
        except urllib.error.HTTPError as e:
            if e.code in (429, 503) and attempt < 29:
                ra = e.headers.get("Retry-After")
                time.sleep(float(ra) if ra and ra.replace(".", "").isdigit() else 3.0 * (attempt + 1))
                continue
            raise


# ---------- 指标 ----------

def verdict(delta, margin):
    """与 gec-core/src/fluency.rs 的定案/灰区/原文更顺三分一致。"""
    if delta > margin:
        return "accept"
    if delta > 0:
        return "review"
    return "reject"


def arm_stats(results, margin, key="delta"):
    """符号命中 / 定案率 / 复查率 / 定案正确率。"""
    n = len(results)
    hit = sum(1 for r in results if r[key] > 0)
    acc = [r for r in results if verdict(r[key], margin) == "accept"]
    rev = [r for r in results if verdict(r[key], margin) == "review"]
    return {
        "n": n,
        "sign_hit": hit / n if n else 0.0,
        "sign_hit_n": hit,
        "decide_rate": len(acc) / n if n else 0.0,
        "review_rate": len(rev) / n if n else 0.0,
        "reject_rate": 1 - (len(acc) + len(rev)) / n if n else 0.0,
        "decide_correct": sum(1 for r in acc if r[key] > 0) / len(acc) if acc else 0.0,
    }


def calibrate_b_threshold(results, target_acc):
    """等安全线:B 臂定案阈值 T* = 定案正确率 ≥ target_acc 的定案率最大点。"""
    diffs = sorted((r["delta"] for r in results), reverse=True)
    n = len(diffs)
    best = None  # (t, decide_rate, correct)
    for i in range(n):
        t = diffs[i]
        band = diffs[:i + 1]
        if not band:
            break
        # 阈值取该点与前一档之间,保证 band 全部 > T;定案集 = diffs > T
        decide = [d for d in diffs if d > t]
        if not decide:
            continue
        corr = sum(1 for d in decide if d > 0) / len(decide)
        if corr >= target_acc and (best is None or len(decide) > best[1]):
            best = (t, len(decide) / n, corr)
    if best is None:
        return {"threshold": None, "note": "无满足安全线的阈值"}
    t, rate, corr = best
    # 阈值取到能完整包含该定案集的最小值下方一点(取该点值本身,band 内均 > 它之外无更优点)
    return {"threshold": t, "decide_rate": rate, "decide_correct": corr}


def spearman(pairs_xy):
    """Spearman 秩相关(纯标准库,平均秩处理并列)。"""
    if len(pairs_xy) < 2:
        return 0.0
    def ranks(vals):
        order = sorted(range(len(vals)), key=lambda i: vals[i])
        rk = [0.0] * len(vals)
        i = 0
        while i < len(order):
            j = i
            while j + 1 < len(order) and vals[order[j + 1]] == vals[order[i]]:
                j += 1
            avg = (i + j) / 2.0 + 1
            for k in range(i, j + 1):
                rk[order[k]] = avg
            i = j + 1
        return rk
    xs = [p[0] for p in pairs_xy]
    ys = [p[1] for p in pairs_xy]
    rx, ry = ranks(xs), ranks(ys)
    mx = sum(rx) / len(rx)
    my = sum(ry) / len(ry)
    num = sum((a - mx) * (b - my) for a, b in zip(rx, ry))
    den = (sum((a - mx) ** 2 for a in rx) * sum((b - my) ** 2 for b in ry)) ** 0.5
    return num / den if den else 0.0


def timed(fn, items, workers):
    t0 = time.perf_counter()
    with ThreadPoolExecutor(workers) as ex:
        out = list(ex.map(fn, items))
    dt = time.perf_counter() - t0
    return out, dt


# ---------- 主流程 ----------

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--base-url", default="http://192.168.1.130:4000/v1")
    ap.add_argument("--api-key", default="")
    ap.add_argument("--gray380", default=GRAY380_DEFAULT)
    ap.add_argument("--skip-cscdns", action="store_true")
    ap.add_argument("--out", default=str(REPO / "tools/rerank-vs-fluency/results/ab_results.json"))
    args = ap.parse_args()

    base_url, api_key = load_endpoint(args)

    # ① CSCDNS 1500:A 臂用缓存,B 臂现跑
    cscdns = None
    if not args.skip_cscdns:
        cached = json.loads(NGRAM_SCORED.read_text())
        if args.limit:
            cached = cached[:args.limit]
        pairs = [{"id": r["id"], "src": r["src"], "fixed": r["fixed"], "cats": r["cats"]} for r in cached]

        def run_b(p):
            sym, fwd = rerank_pair(base_url, api_key, RERANK_MODEL, p["src"], p["fixed"])
            return {"delta_b": sym, "delta_b_fwd": fwd}
        rs, dt = timed(run_b, pairs, args.workers)
        cscdns = [{"id": c["id"], "src": c["src"], "fixed": c["fixed"], "cats": c["cats"],
                   "delta_a": c["delta"], **r} for c, r in zip(cached, rs)]
        cscdns_throughput = {"pairs_per_s": len(rs) / dt, "calls_per_s": 2 * len(rs) / dt,
                             "wall_s": dt, "workers": args.workers}
        print("[cscdns] B 臂 %d 对完成:%.1f 句对/秒(%.1fs)" %
              (len(rs), len(rs) / dt, dt))

    # ② gray380:两臂都现跑
    gray, gray_skipped = build_gray380_pairs(args.gray380, args.limit)
    print("[gray380] 句对 %d(跳过:%s)" % (len(gray), gray_skipped))

    def run_a(p):
        a = fluency_score(base_url, api_key, p["src"])
        b = fluency_score(base_url, api_key, p["fixed"])
        return {**p, "delta_a": b - a}
    ra, dt_a = timed(run_a, gray, args.workers)
    fluency_throughput = {"pairs_per_s": len(ra) / dt_a,
                          "forwards_per_s": 2 * len(ra) / dt_a, "wall_s": dt_a, "workers": args.workers}
    print("[gray380] A 臂 fluency 完成:%.1f 句对/秒(%.1fs, %.0f 次前向/秒)" %
          (len(ra) / dt_a, dt_a, 2 * len(ra) / dt_a))

    def run_b2(p):
        sym, fwd = rerank_pair(base_url, api_key, RERANK_MODEL, p["src"], p["fixed"])
        return {**p, "delta_b": sym, "delta_b_fwd": fwd}
    rb, dt_b = timed(run_b2, gray, args.workers)
    rerank_throughput = {"pairs_per_s": len(rb) / dt_b,
                         "calls_per_s": 2 * len(rb) / dt_b, "wall_s": dt_b, "workers": args.workers}
    print("[gray380] B 臂 rerank 完成:%.1f 句对/秒(%.1fs)" % (len(rb) / dt_b, dt_b))

    # ---- 指标 ----
    out = {"meta": {"margin": MARGIN, "fluency_model": FLUENCY_MODEL, "rerank_model": RERANK_MODEL,
                    "workers": args.workers, "margin_note": "fluency.rs DEFAULT_MARGIN(nat)"},
           "throughput": {}}
    if fluency_throughput:
        out["throughput"]["fluency_gray380"] = fluency_throughput
    if rerank_throughput:
        out["throughput"]["rerank_gray380"] = rerank_throughput
    if cscdns is not None:
        out["throughput"]["rerank_cscdns"] = cscdns_throughput

    if cscdns is not None:
        a_stats = arm_stats([{"delta": r["delta_a"]} for r in cscdns], MARGIN)
        b_stats = arm_stats([{"delta": r["delta_b_fwd"]} for r in cscdns], 0.0)  # 符号命中与阈值无关
        calib = calibrate_b_threshold([{"delta": r["delta_b"]} for r in cscdns],
                                      a_stats["decide_correct"])
        t_star = calib.get("threshold")
        b_stats_t = arm_stats([{"delta": r["delta_b"]} for r in cscdns], t_star) if t_star else None
        rho = spearman([(r["delta_a"], r["delta_b"]) for r in cscdns])
        # 定案分歧:A accept 而 B 非 accept(或反向)
        dis = []
        for r in cscdns:
            va = verdict(r["delta_a"], MARGIN)
            vb = verdict(r["delta_b"], t_star) if t_star else None
            if va == "accept" and vb != "accept":
                dis.append({**r, "verdict_a": va, "verdict_b": vb, "kind": "A定案_B非"})
            elif vb == "accept" and va != "accept":
                dis.append({**r, "verdict_a": va, "verdict_b": vb, "kind": "B定案_A非"})
        out["cscdns1500"] = {"fluency": a_stats, "rerank_sign": b_stats,
                             "rerank_calibrated": {"threshold": t_star, **b_stats_t} if b_stats_t else calib,
                             "spearman": rho, "n_disagreement": len(dis), "disagreements": dis}

    a_gray = arm_stats([{"delta": r["delta_a"]} for r in ra], MARGIN)
    b_gray_sign = arm_stats([{"delta": r["delta_b_fwd"]} for r in rb], 0.0)
    t_star = out.get("cscdns1500", {}).get("rerank_calibrated", {}).get("threshold")
    b_gray = arm_stats([{"delta": r["delta_b"]} for r in rb], t_star) if t_star else b_gray_sign
    rho_gray = spearman([(x["delta_a"], y["delta_b"]) for x, y in zip(ra, rb)])
    out["gray380"] = {"fluency": a_gray, "rerank_sign": b_gray_sign,
                      "rerank_calibrated": b_gray, "spearman": rho_gray,
                      "skipped": gray_skipped}
    out["gray380_detail"] = [{"id": x["id"], "cats": x["cats"], "delta_a": x["delta_a"],
                              "delta_b": y["delta_b"], "delta_b_fwd": y["delta_b_fwd"],
                              "src": x["src"], "fixed": x["fixed"]}
                             for x, y in zip(ra, rb)]

    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out, ensure_ascii=False, indent=1))

    # ---- 汇总表(打印) ----
    def fmt(s):
        return ("符号命中 %.1f%% | 定案 %.1f%% | 复查 %.1f%% | 剔错 %.1f%% | 定案正确 %.1f%%"
                % (100 * s["sign_hit"], 100 * s["decide_rate"], 100 * s["review_rate"],
                   100 * s["reject_rate"], 100 * s["decide_correct"]))
    print("\n==== 汇总 ====")
    if cscdns is not None:
        print("[CSCDNS 1500] A fluency@1.0nat :", fmt(out["cscdns1500"]["fluency"]))
        print("[CSCDNS 1500] B rerank 符号    :", fmt(out["cscdns1500"]["rerank_sign"]))
        rc = out["cscdns1500"]["rerank_calibrated"]
        print("[CSCDNS 1500] B rerank@T*=%s:" % rc.get("threshold"), fmt(rc) if rc.get("n") else rc)
    print("[gray380 %d] A fluency@1.0nat :" % a_gray["n"], fmt(a_gray))
    print("[gray380 %d] B rerank 符号    :" % b_gray_sign["n"], fmt(b_gray_sign))
    if t_star:
        print("[gray380]     B rerank@T*       :", fmt(b_gray))
    print("[gray380] Spearman(ΔA,ΔB) = %.3f" % rho_gray)
    if cscdns is not None:
        print("[CSCDNS 1500] Spearman(ΔA,ΔB) = %.3f,定案分歧 %d 对"
              % (out["cscdns1500"]["spearman"], out["cscdns1500"]["n_disagreement"]))
    for k, v in out["throughput"].items():
        print("[吞吐] %-22s %.2f 句对/秒(%.0fs,workers=%d)" % (k, v["pairs_per_s"], v["wall_s"], v["workers"]))
        if "calls_per_s" in v:
            print("       %-22s %.2f 次调用/秒" % ("", v["calls_per_s"]))
    print("\n明细:", args.out)


if __name__ == "__main__":
    sys.exit(main())