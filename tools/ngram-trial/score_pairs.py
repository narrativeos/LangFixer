#!/usr/bin/env python3
"""n-gram 方向试验 A:Qwen4 教师强制 PPL 差分能否区分「原文」与「修正文」。

用法:python3 tools/ngram-trial/score_pairs.py [--limit 60] [--workers 4]

对 datasets/cecblind_gold.json 的 eval 样本:
1. 用 edits 把 src 复原为 corrected(先按字符偏移试,不符再按字节偏移);
2. 两个版本各发一次 /v1/completions(echo + logprobs),
   取 prompt 区间 token logprob 之和 = log P(句子);
3. 统计 Δ = logP(corrected) - logP(original) 的符号命中率与分类别表现。

信号为正 => Qwen4 的流畅性判断可作为 n-gram 蒸馏打分的教师源。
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
SETTINGS = REPO / "langfixer-settings.json"


def load_endpoint():
    cfg = json.loads(SETTINGS.read_text())
    llm = cfg["llm"]
    # 试验 A 用 gateway 上挂的 Qwen4(R9700 4 卡);settings 里默认模型名可能被改过
    return llm["base_url"].rstrip("/"), llm["api_key"]


def apply_edits(src: str, edits: list) -> str | None:
    """按偏移把 edits 应用到 src;返回修正文,偏移口径对不上则返回 None。"""
    for encoding in ("utf-8", "utf-16-le"):  # 字节偏移 / 字符偏移两种口径
        try:
            data = bytearray(src.encode(encoding))
            ok = True
            for e in edits:
                a, b = e["span"]
                if encoding == "utf-8":
                    seg = data[a:b]
                else:
                    seg = src[a:b].encode("utf-16-le")
                op = {"S": "R"}.get(e["op"], e["op"])  # cscd 用 S 表替换
                if seg.decode(encoding, "replace") != e["src"] or op not in ("R", "D", "I"):
                    ok = False
                    break
                repl = {"R": e["ref"].encode(encoding), "D": b"", "I": e["ref"].encode(encoding)}[op]
                data[a:b] = repl
            if ok:
                return data.decode(encoding)
        except Exception:
            continue
    return None


def score_text(base_url: str, api_key: str, model: str, text: str) -> float:
    """教师强制 log P(text):echo 打分,prompt 区间求和(首 token 无 logprob,丢弃)。"""
    body = json.dumps({
        "model": model,
        "prompt": text,
        "max_tokens": 1,
        "echo": True,
        "logprobs": 3,
        "temperature": 0,
    }).encode()
    for attempt in range(10):
        req = urllib.request.Request(
            base_url + "/completions", data=body,
            headers={"Content-Type": "application/json", "Authorization": "Bearer " + api_key},
        )
        try:
            with urllib.request.urlopen(req, timeout=300) as r:
                d = json.load(r)
            break
        except urllib.error.HTTPError as e:
            if e.code in (429, 503) and attempt < 9:
                ra = e.headers.get("Retry-After")
                time.sleep(float(ra) if ra and ra.replace(".", "").isdigit() else 3.0 * (attempt + 1))
                continue
            raise
    else:
        raise RuntimeError("unreachable")
    lp = d["choices"][0].get("logprobs") or {}
    toks, lps = lp.get("tokens") or [], lp.get("token_logprobs") or []
    total = 0.0
    n = 0
    # 重建 prompt 的 token 区间:echo 模式下 prompt token 在前,生成的 1 个 token 在后
    # 用字符累计定位 prompt 边界不可靠(无 offset),故按「排除最后一个」处理生成 token
    for t, l in zip(toks[:-1], lps[:-1]):
        if l is not None:
            total += l
            n += 1
    if n == 0:
        raise ValueError("no prompt logprobs for %r" % text[:40])
    # 整句 logP 总和:切分无关(BPE 会因单字修改改变邻接切分,按 token 均一会有偏)
    return total


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--limit", type=int, default=60)
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--model", default="Qwen4-35B-A3B")
    ap.add_argument("--gold", default=str(REPO / "datasets/cecblind_gold.json"))
    ap.add_argument("--out", default=str(REPO / "tools/ngram-trial/score_pairs_result.json"))
    ap.add_argument("--only-sub", action="store_true", help="只取含 char-sub/word-sub 的样本")
    args = ap.parse_args()

    base_url, api_key = load_endpoint()
    gold = json.loads(Path(args.gold).read_text())
    pairs, skipped = [], 0
    want_subs = args.only_sub
    for row in gold:
        if row.get("split") not in ("eval", "cscd", "cscdns"):
            continue
        if want_subs and not any(e["cat"] in ("char-sub", "word-sub") for e in row.get("edits", [])):
            continue
        fixed = apply_edits(row["src"], row["edits"])
        if fixed is None:
            skipped += 1
            continue
        cats = sorted({e["cat"] for e in row["edits"]})
        pairs.append({"id": row.get("id", len(pairs)), "src": row["src"], "fixed": fixed, "cats": cats})
        if len(pairs) >= args.limit:
            break
    print("可用句对: %d(偏移不匹配跳过 %d)" % (len(pairs), skipped))

    def work(p):
        a = score_text(base_url, api_key, args.model, p["src"])
        b = score_text(base_url, api_key, args.model, p["fixed"])
        return {**p, "logp_src": a, "logp_fixed": b, "delta": b - a}

    with ThreadPoolExecutor(args.workers) as ex:
        results = list(ex.map(work, pairs))

    good = [r for r in results if r["delta"] > 0]
    print("\nΔ = logP(corrected) − logP(original),按 token 均一:")
    print("  符号命中(corrected 更流畅): %d / %d = %.0f%%"
          % (len(good), len(results), 100 * len(good) / max(1, len(results))))
    by_cat = {}
    for r in results:
        for c in r["cats"]:
            by_cat.setdefault(c, []).append(r["delta"] > 0)
    for c, votes in sorted(by_cat.items()):
        print("  %-12s %d/%d" % (c, sum(votes), len(votes)))
    Path(args.out).write_text(json.dumps(results, ensure_ascii=False, indent=1))
    print("\n明细写入", args.out)


if __name__ == "__main__":
    sys.exit(main())