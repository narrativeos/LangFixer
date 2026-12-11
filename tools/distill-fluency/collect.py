#!/usr/bin/env python3
"""③ 蒸馏数据收集:Qwen4-35B 教师对编辑实例逐个打分(可续跑)。

对每个句对(src + gold edits):
1. 打原句 logP(教师强制整句求和,口径 = ngram-trial score_pairs.score_text,
   零重造,经 rerank-vs-fluency/ab_eval 的重试包装);
2. 对每个编辑单独应用 → 隔离句 Sᵢ,打 logP(Sᵢ);
   该编辑的 fluency 归因 Δᵢ = logP(Sᵢ) − logP(src)。

句对 Δ 的可加性是建表假设(编辑间交互忽略——教师标签验证在整句口径上做,
建表只消费逐编辑归因);mucgec 类密编辑句的 Σ Δᵢ 与整句 Δ 的偏差在
REPORT.md 的验证数字里体现。

**多编辑行的归因口径(--redo-multi 重标)**:隔离句归因(logP(仅应用第 i 个
编辑) − logP(原句)——错误语境)在密编辑句上会把符号弄反(首版 gray380
失败 75 对里 60 对是它)。改为**修正语境归因**:Δᵢ = logP(全修正句) −
logP(把第 i 个编辑退回错误的句子)——「修正语境里修好这一处值多少」;
单编辑行两口径同句(不变),多编辑行重打(每行 k+1 次前向)。
建表键不受影响(深度 0 键无上下文;行 src 仍为原错误句)。

数据源(全部带 span 的金集;评估侧 CSCDNS 1500 / gray380 零重叠):
  cscdns(除 1500 评估对,按 src 排除)、cscd、mucgec、midu、
  nacgec、sig13、sig14、nlpcc23、cecblind(首版扩容轮 2026-12-12 加入,
  补同音/形近混淆对覆盖——首版 4 源对评估侧 44% 编辑落空)、
  proddetect、govcn(2026-12-12 扩容轮·遗留 42 ③:生产检测库真实采纳修订 +
  公文池已知位置注入,expand_gold.py 生成,与 9 金集同构同法标注;文件缺失则跳过)。

用法:
  python3 tools/distill-fluency/collect.py [--workers 4] [--limit 0]
      [--out data/teacher_scores.jsonl]
中断续跑:已完成的 (source,row) 行自动跳过。
"""
import argparse
import json
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools" / "ngram-trial"))
sys.path.insert(0, str(REPO / "tools" / "rerank-vs-fluency"))
sys.path.insert(0, str(REPO / "tools" / "distill-fluency"))
from ab_eval import FLUENCY_MODEL, fluency_score, load_endpoint  # 口径零重造
from common import apply_single, byte_spans_ok

# 评估侧排除源:CSCDNS 已打分缓存的 1500 对(src 匹配)
EVAL_CACHE = REPO / "tools" / "ngram-trial" / "cscdns_scored_sum.json"

SOURCES = {
    "cscdns": ("datasets/cscdns_gold.json", True),   # (路径, 排除评估 1500 对)
    "cscd": ("datasets/cscd_gold.json", False),
    "mucgec": ("datasets/mucgec_gold.json", False),
    "midu": ("datasets/midu_gold.json", False),
    # 首版扩容轮(补混淆对覆盖,验收两集零重叠)
    "nacgec": ("datasets/nacgec_gold.json", False),
    "sig13": ("datasets/sig13_gold.json", False),
    "sig14": ("datasets/sig14_gold.json", False),
    "nlpcc23": ("datasets/nlpcc23_gold.json", False),
    "cecblind": ("datasets/cecblind_gold.json", False),
    # 扩容轮 2026-12-12(遗留 42 ③):生产检测库 + 公文池(expand_gold.py 生成;
    # 文件未生成时跳过,不影响 9 源复跑)
    "proddetect": ("tools/distill-fluency/data/gold_proddetect.json", False),
    "govcn": ("tools/distill-fluency/data/gold_govcn.json", False),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--limit", type=int, default=0, help="每源行数上限(调试)")
    ap.add_argument("--sources", default=",".join(SOURCES))
    ap.add_argument("--out", default=str(Path(__file__).parent / "data" / "teacher_scores.jsonl"))
    ap.add_argument("--base-url", default="http://192.168.1.130:4000/v1")
    ap.add_argument("--api-key", default="")
    ap.add_argument("--redo-multi", action="store_true",
                    help="多编辑行重标为修正语境归因(已重标行按 rev 标记跳过)")
    ap.add_argument("--redo-isolated", action="store_true",
                    help="全部行重标回隔离句归因(错误语境;教师自身分解口径,gray380 实测更优)")
    args = ap.parse_args()

    base_url, api_key = load_endpoint(args)
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)

    # 续跑:已完成行
    done = set()
    if out_path.exists():
        for line in out_path.read_text().splitlines():
            if line.strip():
                r = json.loads(line)
                done.add((r["source"], r["row"]))

    eval_srcs = {r["src"] for r in json.loads(EVAL_CACHE.read_text())}
    from concurrent.futures import ThreadPoolExecutor

    jobs = []
    for source in args.sources.split(","):
        path, excl = SOURCES[source]
        gold_path = REPO / path
        if not gold_path.exists():
            print(f"[skip] {source}:{path} 未生成(expand_gold.py),跳过")
            continue
        rows = json.loads(gold_path.read_text())
        if args.limit:
            rows = rows[: args.limit]
        for i, row in enumerate(rows):
            edits = row["edits"]
            if not edits:
                continue
            if excl and row["src"] in eval_srcs:
                continue
            if (source, i) in done:
                continue
            jobs.append((source, i, row))

    print(f"待打分 {len(jobs)} 句对(已完成 {len(done)} 跳过),{args.workers} workers")
    n_fwd = 0

    if args.redo_multi:
        redo_multi(base_url, api_key, out_path, args.workers)
        return
    if args.redo_isolated:
        redo_isolated(base_url, api_key, out_path, args.workers)
        return

    def run(job):
        nonlocal n_fwd
        source, i, row = job
        src = row["src"]
        # 偏移口径:cscdns/cscd/mucu/midu 金集 span 为 utf-8 字节;不符则整行弃(记名)
        if not byte_spans_ok(src, row["edits"]):
            return {"source": source, "row": i, "src": src, "skipped": "offset_broken"}
        base_lp = fluency_score(base_url, api_key, src)
        n_fwd += 1
        inst = []
        for e in row["edits"]:
            iso = apply_single(src, e)
            if iso is None:
                continue
            lp = fluency_score(base_url, api_key, iso)
            n_fwd += 1
            inst.append({"op": e["op"], "span": e["span"], "src": e.get("src", ""),
                         "ref": e.get("ref", ""), "iso_logp": lp, "delta": lp - base_lp})
        return {"source": source, "row": i, "src": src, "src_logp": base_lp, "edits": inst}

    t0 = 0
    with out_path.open("a") as f:
        with ThreadPoolExecutor(args.workers) as ex:
            for k, r in enumerate(ex.map(run, jobs)):
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
                if (k + 1) % 200 == 0:
                    import time
                    f.flush()
                    print(f"  {k + 1}/{len(jobs)} 行(前向 ≈{n_fwd})")
    print(f"完成:≈{n_fwd} 次前向 → {out_path}")


def redo_isolated(base_url: str, api_key: str, out_path: Path, workers: int) -> None:
    """全部行重标回隔离句归因(与首轮 collect 同口径)——覆盖 --redo-multi 的
    修正语境标签;教师自身逐编辑分解在 gray380 上实测隔离句口径更优
    (88.5% vs 修正语境建表 78.7%),两口径的选择写进 REPORT.md。"""
    from concurrent.futures import ThreadPoolExecutor

    rows = [json.loads(l) for l in out_path.read_text().splitlines() if l.strip()]
    todo = [r for r in rows if "edits" in r and r.get("source") != "augment" and r.get("isolated") is not True]
    print(f"隔离句归因重标 {len(todo)} 行")
    n_fwd = [0]

    def run(r):
        base = r.get("src_logp")
        if base is None:
            base = fluency_score(base_url, api_key, r["src"])
            n_fwd[0] += 1
        new_edits = []
        changed = False
        for e in r["edits"]:
            iso = apply_single(r["src"], e)
            if iso is None or iso == r["src"]:
                new_edits.append(e)
                continue
            lp = fluency_score(base_url, api_key, iso)
            n_fwd[0] += 1
            ne = dict(e)
            ne["iso_logp"] = lp
            ne["delta"] = lp - base
            new_edits.append(ne)
            changed = True
        out = dict(r)
        out["edits"] = new_edits
        out["isolated"] = True
        return out if changed or base != r.get("src_logp") else out

    replaced = {}
    with ThreadPoolExecutor(workers) as ex:
        for k, nr in enumerate(ex.map(run, todo)):
            if nr is None:
                continue
            replaced[(nr["source"], nr["row"])] = nr
            if (k + 1) % 200 == 0:
                print(f"  {k + 1}/{len(todo)} 行(前向 ≈{n_fwd[0]})")
    for r in rows:
        nr = replaced.get((r["source"], r["row"]))
        if nr is not None:
            r.clear()
            r.update(nr)
    out_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n")
    print(f"完成:≈{n_fwd[0]} 次前向,{len(replaced)} 行重标 → {out_path}")


def redo_multi(base_url: str, api_key: str, out_path: Path, workers: int) -> None:
    """多编辑行重标:修正语境归因 Δᵢ = logP(全修正句) − logP(除 i 外全应用的句)。

    应用口径零重造(score_pairs.apply_edits);行内打 rev 标记供续跑跳过。"""
    from concurrent.futures import ThreadPoolExecutor

    def apply_desc(src: str, edits: list) -> str | None:
        """右到左应用给定编辑(每 span 一条)——左邻编辑的偏移不受右侧替换
        长度变化影响;字节/字符双口径容错同 score_pairs.apply_edits。"""
        for encoding in ("utf-8", "utf-16-le"):
            try:
                data = bytearray(src.encode(encoding))
                order = sorted(range(len(edits)), key=lambda j: -edits[j]["span"][0])
                ok = True
                for j in order:
                    e = edits[j]
                    a, b = e["span"]
                    if a < 0 or b > len(data):
                        ok = False
                        break
                    if encoding == "utf-8":
                        seg = data[a:b]
                    else:
                        seg = src[a:b].encode("utf-16-le")
                    if seg.decode(encoding, "replace") != e.get("src", ""):
                        ok = False
                        break
                    repl = {"R": e["ref"].encode(encoding), "D": b"", "I": e["ref"].encode(encoding)}[e["op"]]
                    data[a:b] = repl
                if ok:
                    return bytes(data).decode(encoding)
            except Exception:
                continue
        return None

    rows = [json.loads(l) for l in out_path.read_text().splitlines() if l.strip()]
    # 忽略 rev 标记全量重算(幂等);augment 行不参与——其 edits 是同对多实例
    # (不同句上),不是同一句上的顺序编辑序列
    todo = [r for r in rows if len(r.get("edits", [])) >= 2 and r.get("source") != "augment"]
    print(f"多编辑行重标 {len(todo)} 行(修正语境归因)")
    n_fwd = [0]

    def run(r):
        edits = r["edits"]
        # 同 span 去重(mucgec 多标注:同位不同 ref 的备选编辑):每 span 取首标注建修正句
        groups, order_spans = {}, []
        for e in edits:
            k = tuple(e["span"])
            if k not in groups:
                groups[k] = []
                order_spans.append(k)
            groups[k].append(e)
        fixed = apply_desc(r["src"], [groups[k][0] for k in order_spans])
        if fixed is None:
            return None
        lp_fixed = fluency_score(base_url, api_key, fixed)
        n_fwd[0] += 1
        new_edits = []
        for e in edits:
            k = tuple(e["span"])
            # 撤销句 = 修正句减去本编辑的修正(同 span 组整组退回原文;其余 span 取首标注)
            picks = [groups[kk][0] for kk in order_spans if kk != k]
            revoked = apply_desc(r["src"], picks) if picks else r["src"]
            if revoked is None:
                new_edits.append(e)
                continue
            lp_rev = fluency_score(base_url, api_key, revoked)
            n_fwd[0] += 1
            ne = dict(e)
            ne["iso_logp"] = lp_fixed
            ne["delta"] = lp_fixed - lp_rev
            new_edits.append(ne)
        out = dict(r)
        out["edits"] = new_edits
        out["rev"] = True
        return out

    replaced = {}
    with ThreadPoolExecutor(workers) as ex:
        for k, nr in enumerate(ex.map(run, todo)):
            if nr is None:
                continue
            replaced[(nr["source"], nr["row"])] = nr
            if (k + 1) % 200 == 0:
                print(f"  {k + 1}/{len(todo)} 行(前向 ≈{n_fwd[0]})")
    for r in rows:
        nr = replaced.get((r["source"], r["row"]))
        if nr is not None:
            r.clear()
            r.update(nr)
    out_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n")
    print(f"完成:≈{n_fwd[0]} 次前向,{len(replaced)} 行重标 → {out_path}")


if __name__ == "__main__":
    main()