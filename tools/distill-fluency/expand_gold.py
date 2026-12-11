#!/usr/bin/env python3
"""③ 蒸馏扩容:9 金集之外的真实语料 → gold 同构行(可续跑标注)。

两个新源(遗留条目 42 ③ 的「生产检测库、scrape_govcn 公文池」):

1. **proddetect**(生产检测库):langfixer.db 的 detect_history / mistakes 里
   用户真实采纳修订行(text ≠ corrected_text)。SequenceMatcher 逐字符对齐出
   净修订 → op S/D/I(与金集同码;collect 侧 S→R 归一),字符坐标换 utf-8 字节
   span(byte_spans_ok 同口径)。按 (src, corrected) 去重。
2. **govcn**(scrape_govcn 公文池):干净句(data/govcn_clean.txt)上做
   **已知位置注入**——混淆对词表(9 金集 R 型编辑对 + cec_confusable 表)取
   含 ref 的句,首处 ref 污染成 src 得错误句;span 构造即知,与 augment.py
   反向合成同向(原文带错 → 修正),但语料是**真实公文语境**且行内可多编辑
   (70% 单编辑 / 30% 2–3 编辑,补密编辑句的语境覆盖)。

两源产物与 9 金集同构 → collect.py 直接按 gold 同法标注(隔离句归因),
零重造。行索引确定性:govcn 逐句独立种子(SEED × 句哈希)——scrape 续抓
后重新生成 gold 是**追加稳定**的(既有行内容与行号不变,只追加新行),
collect 可分波打分、续跑安全。

用法:
  python3 tools/distill-fluency/expand_gold.py --prod     # 生成 gold_proddetect.json
  python3 tools/distill-fluency/expand_gold.py --govcn    # 生成 gold_govcn.json
"""
import argparse
import hashlib
import json
import random
import sqlite3
import sys
from difflib import SequenceMatcher
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
sys.path.insert(0, str(HERE))
from common import byte_spans_ok  # span 口径自检同 collect

PROD_DB_DEFAULT = Path.home() / "github/narrativeos/LangFixer/langfixer.db"
GOLD_FILES = [
    "datasets/cscdns_gold.json", "datasets/cscd_gold.json", "datasets/mucgec_gold.json",
    "datasets/midu_gold.json", "datasets/nacgec_gold.json", "datasets/sig13_gold.json",
    "datasets/sig14_gold.json", "datasets/nlpcc23_gold.json", "datasets/cecblind_gold.json",
]
CONFUSABLE_TSV = REPO / "datasets/cec_confusable_candidates.tsv"
SEED = 43


def char_spans_to_bytes(src: str, char_ops: list[dict]) -> list[dict] | None:
    """字符坐标编辑 → utf-8 字节 span(金集口径);越界/对不上返回 None。"""
    data = src.encode("utf-8")
    # 字符下标 → 字节下标的映射表(一次算好)
    c2b = [len(src[:i].encode("utf-8")) for i in range(len(src) + 1)]
    out = []
    for e in char_ops:
        a, b = e["a"], e["b"]
        if a < 0 or b > len(src) or a > b:
            return None
        out.append({"op": e["op"], "src": src[a:b] if e["op"] in ("S", "D") else "",
                    "ref": e["ref"], "span": [c2b[a], c2b[b]]})
    return out


def build_proddetect(db_path: Path, out_path: Path) -> None:
    con = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    rows = con.execute(
        "select text, corrected_text from detect_history "
        "where coalesce(corrected_text,'')<>'' order by id").fetchall()
    rows += con.execute(
        "select original, correction from mistakes "
        "where coalesce(correction,'')<>''").fetchall()
    seen_pair, seen_src = set(), set()
    gold = []
    for text, corrected in rows:
        src, dst = text.strip(), corrected.strip()
        if not src or not dst or src == dst:
            continue
        key = (src, dst)
        if key in seen_pair:
            continue
        seen_pair.add(key)
        ops = []
        for tag, i1, i2, j1, j2 in SequenceMatcher(None, src, dst, autojunk=False).get_opcodes():
            if tag == "equal":
                continue
            if tag == "insert":
                ops.append({"op": "I", "a": i1, "b": i1, "ref": dst[j1:j2]})
            elif tag == "delete":
                ops.append({"op": "D", "a": i1, "b": i2, "ref": src[i1:i2]})
            else:
                ops.append({"op": "S", "a": i1, "b": i2, "ref": dst[j1:j2]})
        # 纯插入行:span 空段,a==b,collect 的 apply_single 走 I 分支
        edits = char_spans_to_bytes(src, ops)
        if edits is None or not edits:
            continue
        if not all(0 <= e["span"][0] <= e["span"][1] <= len(src.encode("utf-8")) for e in edits):
            continue
        if not byte_spans_ok(src, edits):
            continue
        seen_src.add(src)
        gold.append({"src": src, "edits": edits})
    out_path.write_text(json.dumps(gold, ensure_ascii=False) + "\n")
    n_ed = sum(len(r["edits"]) for r in gold)
    print(f"proddetect:{db_path} → {out_path.name} {len(gold)} 句对 / {n_ed} 编辑"
          f"(平均 {n_ed / max(1, len(gold)):.2f})")


def confusable_vocab() -> list[tuple[str, str]]:
    """混淆对词表:9 金集 R 型编辑对 + cec_confusable 表(src 误写, ref 应写)。"""
    pairs: list[tuple[str, str]] = []
    seen = set()
    for f in GOLD_FILES:
        for row in json.loads((REPO / f).read_text()):
            for e in row.get("edits", []):
                if {"S": "R"}.get(e["op"], e["op"]) != "R":
                    continue
                s, ref = e.get("src", ""), e.get("ref", "")
                if s and ref and s != ref and len(s) <= 4 and len(ref) <= 8:
                    if (s, ref) not in seen:
                        seen.add((s, ref))
                        pairs.append((s, ref))
    if CONFUSABLE_TSV.exists():
        for line in CONFUSABLE_TSV.read_text().splitlines():
            p = line.split("\t")
            if len(p) >= 2 and p[0] and p[1] and p[0] != p[1] and (p[0], p[1]) not in seen:
                seen.add((p[0], p[1]))
                pairs.append((p[0], p[1]))
    return pairs


def build_govcn(clean_path: Path, out_path: Path, per_sent_max: int = 3) -> None:
    """干净公文句 → 已知位置注入错误句(gold 同构;反向合成同 augment 方向)。"""
    sents = [l.strip() for l in clean_path.read_text().splitlines()
             if len(l.strip()) >= 20]
    vocab = confusable_vocab()
    gold = []
    for s in sents:
        # 逐句独立种子(句哈希):scrape 续抓后重生成 gold 追加稳定,
        # 既有行内容与行号不变 → collect 分波打分续跑安全
        rng = random.Random(SEED * 1_000_003 + int.from_bytes(
            hashlib.blake2b(s.encode("utf-8"), digest_size=4).digest(), "big"))
        n_ed = 1 if rng.random() < 0.7 else rng.randint(2, per_sent_max)
        # 该句可用的对(ref 在句中出现过);抽取互不重叠的注入位(干净句坐标)
        cands = [p for p in vocab if p[1] in s]
        if not cands:
            continue
        picks: list[tuple[int, str, str]] = []  # (pos, mis, cor)
        used: list[tuple[int, int]] = []  # 已占字符区间(干净句坐标)
        attempts = 0
        while len(picks) < n_ed and attempts < n_ed * 4:
            attempts += 1
            mis, cor = cands[rng.randrange(len(cands))]
            if any(p[1] == mis and p[2] == cor for p in picks):
                continue  # 同句不重复同一对
            spots = []
            i = s.find(cor)
            while i != -1:
                if all(i + len(cor) <= ua or i >= ub for ua, ub in used):
                    spots.append(i)
                i = s.find(cor, i + 1)
            if not spots:
                continue
            k = rng.choice(spots)
            picks.append((k, mis, cor))
            used.append((k, k + len(cor)))
        if not picks:
            continue
        # 左到右在干净句上应用替换 → 错误句;span 一律最终错误句字节口径
        # (前序编辑的长度差累加进后序字节偏移,互不重叠故可线性换算)
        picks.sort(key=lambda t: t[0])
        c2b = [len(s[:i].encode("utf-8")) for i in range(len(s) + 1)]
        corrupted_parts, new_edits = [], []
        last, cum = 0, 0
        for pos, mis, cor in picks:
            corrupted_parts.append(s[last:pos] + mis)
            # 前序编辑(均已 sort 在 pos 之前)的长度差累入 cum;
            # 最终错误句上 pos 的字节位 = 干净句字节位 + cum
            a = c2b[pos] + cum
            b = a + len(mis.encode("utf-8"))
            new_edits.append({"op": "S", "src": mis, "ref": cor, "span": [a, b]})
            cum += len(mis.encode("utf-8")) - len(cor.encode("utf-8"))
            last = pos + len(cor)
        corrupted_parts.append(s[last:])
        corrupted = "".join(corrupted_parts)
        if corrupted == s or not byte_spans_ok(corrupted, new_edits):
            continue
        gold.append({"src": corrupted, "edits": new_edits})
    out_path.write_text(json.dumps(gold, ensure_ascii=False) + "\n")
    n_ed = sum(len(r["edits"]) for r in gold)
    dense = sum(1 for r in gold if len(r["edits"]) >= 2)
    print(f"govcn:{clean_path.name} → {out_path.name} {len(gold)} 句对 / {n_ed} 编辑"
          f"(≥2 编辑 {dense},平均 {n_ed / max(1, len(gold)):.2f})")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--prod", action="store_true")
    ap.add_argument("--govcn", action="store_true")
    ap.add_argument("--db", default=str(PROD_DB_DEFAULT))
    ap.add_argument("--clean", default=str(HERE / "data" / "govcn_clean.txt"))
    ap.add_argument("--out-prod", default=str(HERE / "data" / "gold_proddetect.json"))
    ap.add_argument("--out-govcn", default=str(HERE / "data" / "gold_govcn.json"))
    args = ap.parse_args()
    if args.prod:
        build_proddetect(Path(args.db), Path(args.out_prod))
    if args.govcn:
        build_govcn(Path(args.clean), Path(args.out_govcn))
    if not (args.prod or args.govcn):
        ap.print_help()


if __name__ == "__main__":
    main()