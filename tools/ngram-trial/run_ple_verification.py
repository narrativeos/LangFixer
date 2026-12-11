#!/usr/bin/env python3
"""本地驱动:从真实语料抽 3-gram,在 192.168.1.100(CPU 侧)对真 PLE Q8_0 表跑 verify_ple_rows.py。

- 语料:tools/ngram-trial/cscdns_scored_sum.json 的 1500 条真实中文纠错句(src+fixed)。
- 分词:/tmp/q4-tokenizer.json(Qwen4 tokenizer-compat,本机已有)。
- 抽样(seed 固定):N 条 3-gram + 共享 2-gram 前缀的配对(验 2-gram 头行向量逐字节相同)。
- 远端只读 mmap 张量,不占卡、不动 Strata 服务;结果 JSON 落盘到本目录。

用法:python3 tools/ngram-trial/run_ple_verification.py [--n 256] [--pairs 24]
"""
import argparse
import json
import random
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CORPUS = HERE / "cscdns_scored_sum.json"
TOK_JSON = Path("/tmp/q4-tokenizer.json")
HOST = "jiulu@192.168.1.100"
GGUF = "/mnt/data/services/Strata/models/qwen4-35b-a3b/Qwen4-35B-A3B-PLE-Q8_0.gguf"
OUT = HERE / "ple_verify_output.json"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=256)
    ap.add_argument("--pairs", type=int, default=24)
    args = ap.parse_args()

    if not TOK_JSON.exists():
        sys.exit("缺 /tmp/q4-tokenizer.json(见 ngram_hash.py 头说明重建)")
    from tokenizers import Tokenizer
    tok = Tokenizer.from_file(str(TOK_JSON))
    eos = tok.token_to_id("<|endoftext|>")
    if eos is None:
        eos = 248_044

    corpus = json.loads(CORPUS.read_text())
    texts = []
    for row in corpus:
        texts.append(row["src"])
        if row.get("fixed") and row["fixed"] != row["src"]:
            texts.append(row["fixed"])

    # 收集全部 3-gram 与 2-gram 前缀分组
    all_grams, by_prefix = [], {}
    for text in texts:
        ids = tok.encode(text).ids
        for i in range(2, len(ids)):
            g = (ids[i - 2], ids[i - 1], ids[i])
            all_grams.append(g)
            by_prefix.setdefault(g[:2], set()).add(g[2])
    print("语料 %d 条文本,%d 个 3-gram,%d 个 2-gram 前缀" % (len(texts), len(all_grams), len(by_prefix)))

    rng = random.Random(0)
    sample = rng.sample(all_grams, min(args.n, len(all_grams)))

    # 前缀配对:同一 (t0,t1) 下取两个不同 t2
    multi = [(p, sorted(ts)) for p, ts in by_prefix.items() if len(ts) >= 2]
    rng.shuffle(multi)
    pairs = []
    for (t0, t1), ts in multi:
        if len(pairs) >= args.pairs:
            break
        bs = [[c] for c in rng.sample(ts, 2)]
        pairs.append({"a": [t0, t1], "bs": bs})

    grams = {"eos": eos, "grams3": [list(g) for g in sample], "prefix_pairs": pairs}
    local_json = Path("/tmp/ple_grams.json")
    local_json.write_text(json.dumps(grams))

    # 远端执行
    subprocess.run(["scp", "-q", str(HERE / "verify_ple_rows.py"), str(HERE / "ngram_hash.py"),
                    str(local_json), HOST + ":/tmp/"], check=True)
    r = subprocess.run(["ssh", "-o", "BatchMode=yes", HOST,
                        "cd /tmp && timeout 600 python3 verify_ple_rows.py %s /tmp/ple_grams.json" % GGUF],
                       capture_output=True, text=True, timeout=660)
    if r.returncode != 0:
        sys.exit("远端失败 rc=%d\n%s\n%s" % (r.returncode, r.stdout[-2000:], r.stderr[-2000:]))
    report = json.loads(r.stdout)
    OUT.write_text(json.dumps(report, ensure_ascii=False, indent=1))
    print("报告已写入", OUT)

    A, B, C, D, E = (report["A_constants_vs_gguf_meta"], report["B_sample_rows"],
                     report["C_prefix_pair"], report["D_row_vectors"],
                     report["E_before_after"])
    print("\n== 判定摘要 ==")
    print("A 派生 vs 真表元数据: 乘数 %s | 头行空间 %s | 头偏移 %s | 总行数 %s" % (
        A["multipliers_match"], A["head_vocab_sizes_match"], A["head_offsets_match"], A["total_rows_match"]))
    print("B 抽样 3-gram:%d 条,越界 %d,头覆盖 %d..%d" % (
        B["n_grams"], B["out_of_range"], B["head_coverage_min"], B["head_coverage_max"]))
    print("C 前缀共享:2-gram 头行号可解码 %d/%d,3-gram 头行号互异 %d/%d 对" % (
        C["bigram_rows_decodable"], C["pairs"], C["trigram_rows_distinguishable"], C["pairs_evaluated"]))
    print("D 行向量:抽样 %d,范数 %.3f..%.3f(均值 %.3f),标度全正 %s,边界行可解码 %s" % (
        D["n_sampled"], D["norm_min"], D["norm_max"], D["norm_mean"],
        D["all_scales_positive"], all(v["finite"] for v in D["boundary"].values())))
    print("E 修复前后:精确行号重合 %d/%d,旧行号落入新头区 %d,平均行距 %.0f" % (
        E["exact_row_matches"], E["comparisons"], E["old_row_lands_in_new_head_range"],
        E["abs_row_distance_mean"]))


if __name__ == "__main__":
    main()