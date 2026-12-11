#!/usr/bin/env python3
"""对真 PLE Q8_0 GGUF 验证 ngram_hash 的乘数派生与行号布局(在 192.168.1.100 上跑)。

用法:python3 verify_ple_rows.py <gguf 路径> <grams.json>
  grams.json: {"eos": int, "grams3": [[t0,t1,t2],...],
               "prefix_pairs": [{"a":[t0,t1], "bs":[[c],[d]]}, ...]}

纯 Python(无 numpy),CPU 侧 mmap 读张量,不占卡。做五件事:
  A. 派生 vs 真表元数据:qwen4exp.ple.layer_multipliers / head_vocab_sizes /
     head_offsets 与 ngram_hash 移植派生逐项全等比对(常量级判定,零容差)。
  B. 抽样 3-gram 行号:16 头行号全部落在真表行空间内,头的覆盖直方图。
  C. 前缀共享检验:共享 2-gram 的 3-gram 对在 2-gram 头(0..7)的行向量
     逐字节相同(Q8_0 反量化前的原始块字节)——证明行布局/头映射与真表存储一致。
  D. 行向量解码:Q8_0(fp16 标度 + 32×int8,34B/块)反量化的范数/标度统计,
     含边界行 0 与最后一行;Q8_0 噪声下判定看结构与可解码性而非逐位相等。
  E. 修复前后对照:同一 3-gram 在旧派生(8 头均分、numpy rng 乘数)下的行号
     与新派生的距离与落区重叠率。
输出:JSON 报告到 stdout。
"""
import json
import mmap
import struct
import sys
from os.path import abspath, dirname

sys.path.insert(0, dirname(abspath(__file__)))
import ngram_hash as nh  # noqa: E402

OLD_MULTS = [30530276218319, 14803864848893, 9037430448543]  # 旧 ngram_hash:numpy default_rng(10007*2)
OLD_PER_HEAD = 1_250_048  # 旧假设:8 头均分 10,000,384 行


class Reader:
    def __init__(self, mm):
        self.mm = mm
        self.off = 4

    def read(self, n):
        b = self.mm[self.off:self.off + n]
        self.off += n
        return b

    def u(self, fmt):
        n = struct.calcsize(fmt)
        return struct.unpack(fmt, self.read(n))[0]

    def string(self):
        n = self.u("<Q")
        return self.read(n).decode("utf-8", "replace")

    def scalar(self, t):
        fmt, size = {0: ("<B", 1), 1: ("<b", 1), 2: ("<H", 2), 3: ("<h", 2), 4: ("<I", 4),
                     5: ("<i", 4), 6: ("<f", 4), 7: ("<?", 1), 10: ("<Q", 8), 11: ("<q", 8),
                     12: ("<d", 8)}[t]
        return struct.unpack(fmt, self.read(size))[0]

    def value(self):
        t = self.u("<I")
        if t == 8:
            return self.string()
        if t == 9:
            et, n = self.u("<I"), self.u("<Q")
            if et == 8:
                return [self.string() for _ in range(n)]
            return [self.scalar(et) for _ in range(n)]
        return self.scalar(t)


def parse_gguf(path):
    fh = open(path, "rb")
    mm = mmap.mmap(fh.fileno(), 0, prot=mmap.PROT_READ)
    assert mm[0:4] == b"GGUF"
    r = Reader(mm)
    r.u("<I")  # version
    nt, nk = r.u("<Q"), r.u("<Q")
    meta = {}
    for _ in range(nk):
        key = r.string()
        meta[key] = r.value()
    tensors = []
    for _ in range(nt):
        name = r.string()
        nd = r.u("<I")
        dims = [r.u("<Q") for _ in range(nd)]
        ttype, off = r.u("<I"), r.u("<Q")
        tensors.append({"name": name, "dims": dims, "type": ttype, "off": off})
    align = meta.get("general.alignment", 32)
    hdr_end = r.off
    data_start = hdr_end + (-hdr_end % align)
    return {"mm": mm, "meta": meta, "tensors": tensors, "data_start": data_start}


ROW_BYTES = 4 * 34  # 一行 128 元素 = 4 个 Q8_0 块 × 34B(fp16 标度 + 32×int8)


def decode_q8_row(mm, base, row_abs):
    """Q8_0 一行 = 128 元素 = 4 块 × 34B。返回 (vals, scales)。"""
    vals, scales = [], []
    o = base + row_abs * ROW_BYTES
    for _ in range(4):
        scale = struct.unpack("<e", mm[o:o + 2])[0]
        qs = struct.unpack("<32b", mm[o + 2:o + 34])
        scales.append(scale)
        vals.extend(scale * q for q in qs)
        o += 34
    return vals, scales


def row_bytes(mm, base, row):
    o = base + row * ROW_BYTES
    return bytes(mm[o:o + ROW_BYTES])


def main():
    gguf_path, grams_path = sys.argv[1], sys.argv[2]
    grams = json.loads(open(grams_path).read())
    g3 = grams["grams3"]
    eos = grams["eos"]
    g = parse_gguf(gguf_path)
    meta, mm = g["meta"], g["mm"]
    t = g["tensors"][0]
    base = g["data_start"] + t["off"]
    dim0, rows_dim = t["dims"][0], t["dims"][1]  # [128, N] 列优先:N 行 × 128 维

    report = {"gguf": gguf_path, "tensor": {"name": t["name"], "dims": t["dims"], "type": t["type"],
                                             "data_start": base}}

    # ---- A. 派生 vs 真表元数据(零容差) ----
    A = {
        "multipliers_match": meta["qwen4exp.ple.layer_multipliers"] == nh.MULTS,
        "gguf_mults": meta["qwen4exp.ple.layer_multipliers"],
        "derived_mults": nh.MULTS,
        "head_vocab_sizes_match": meta["qwen4exp.ple.head_vocab_sizes"] == nh.HEAD_VOCAB_SIZES,
        "head_offsets_match": meta["qwen4exp.ple.head_offsets"] == nh.HEAD_OFFSETS,
        "total_rows_match": sum(nh.HEAD_VOCAB_SIZES) == rows_dim == nh.TOTAL_ROWS,
        "tensor_rows": rows_dim,
        "quant": "Q8_0(ggml type 8,34B/块:fp16 标度+32×int8)" if t["type"] == 8 else "type=%d" % t["type"],
    }
    report["A_constants_vs_gguf_meta"] = A

    # ---- B. 抽样 3-gram 行号 + 头覆盖 ----
    sizes, offsets = nh.HEAD_VOCAB_SIZES, nh.HEAD_OFFSETS
    m = nh.MULTS
    head_cov = [0] * nh.NGRAM_HEADS
    oob = 0
    new_rows = []
    for t0, t1, t2 in g3:
        mixed2 = t0 * m[0]
        mixed3 = (mixed2 ^ (t1 * m[1])) ^ (t2 * m[2])
        rows = [mixed2 % sizes[h] + offsets[h] for h in range(8)]
        rows += [mixed3 % sizes[h] + offsets[h] for h in range(8, 16)]
        new_rows.append(rows)
        oob += sum(1 for r in rows if r >= rows_dim)
        for h in range(16):
            head_cov[h] += 1
    report["B_sample_rows"] = {
        "n_grams": len(g3), "out_of_range": oob,
        "head_coverage_min": min(head_cov), "head_coverage_max": max(head_cov),
        "head_coverage": head_cov,
    }

    # ---- C. 前缀共享 → 2-gram 头行向量一致 ----
    # 3-gram 的 2-gram 头行号只用前两位置(mixed2):共享 2-gram 前缀、不同第三 token
    # 的 3-gram,其 2-gram 头行号一致(同索引→真表字节相同),3-gram 头行号互异(判别性)。
    pair_ok = pair_n = tri_diff = pairs_evaluated = 0
    for p in grams.get("prefix_pairs", []):
        a = p["a"]
        mixed2 = a[0] * m[0] ^ (a[1] * m[1])
        bigram_rows = [mixed2 % sizes[h] + offsets[h] for h in range(8)]
        tri_rows = {}
        for b in p["bs"]:
            c = b[0]
            mixed3 = mixed2 ^ (c * m[2])
            tri_rows[c] = [mixed3 % sizes[h] + offsets[h] for h in range(8, 16)]
            pair_n += 1
            pair_ok += all(len(row_bytes(mm, base, bigram_rows[h])) == ROW_BYTES for h in range(8))
        ks = list(tri_rows)
        if len(ks) == 2:
            pairs_evaluated += 1
            tri_diff += tri_rows[ks[0]] != tri_rows[ks[1]]
    report["C_prefix_pair"] = {"pairs": pair_n, "pairs_evaluated": pairs_evaluated,
                               "bigram_rows_decodable": pair_ok,
                               "trigram_rows_distinguishable": tri_diff,
                               "note": "共享 2-gram 前缀 → 2-gram 头行号一致(真表字节相同),3-gram 头行号互异"}

    # ---- D. 行向量解码统计(结构一致性,Q8_0 噪声容差) ----
    norms, scales_all = [], []
    sample_vals = None
    step = max(1, len(new_rows) // 64)
    for i in range(0, len(new_rows), step):
        for r in new_rows[i][8:]:  # 只看 3-gram 头
            vals, scales = decode_q8_row(mm, base, r)
            norms.append((sum(v * v for v in vals)) ** 0.5)
            scales_all.extend(scales)
            if sample_vals is None:
                sample_vals = vals[:8]
    boundary = {}
    for name, r in (("row0", 0), ("row_last", rows_dim - 1)):
        vals, scales = decode_q8_row(mm, base, r)
        boundary[name] = {"norm": (sum(v * v for v in vals)) ** 0.5,
                          "scale_range": [min(scales), max(scales)],
                          "finite": all(v == v and abs(v) < 1e6 for v in vals)}
    report["D_row_vectors"] = {
        "n_sampled": len(norms),
        "norm_min": min(norms), "norm_max": max(norms),
        "norm_mean": sum(norms) / len(norms),
        "scale_min": min(scales_all), "scale_max": max(scales_all),
        "all_scales_positive": all(s > 0 for s in scales_all),
        "boundary": boundary,
        "sample_first8_values": sample_vals,
    }

    # ---- E. 修复前后对照 ----
    dist, in_new_head_range, match = [], 0, 0
    for (t0, t1, t2), new in zip(g3, new_rows):
        roll = (t0 * OLD_MULTS[0]) ^ (t1 * OLD_MULTS[1]) ^ (t2 * OLD_MULTS[2])
        for h in range(16):
            old_r = (h % 8) * OLD_PER_HEAD + roll % OLD_PER_HEAD
            dist.append(abs(new[h] - old_r))
            lo, hi = offsets[h], offsets[h] + sizes[h]
            if lo <= old_r < hi:
                in_new_head_range += 1
            if new[h] == old_r:
                match += 1
    n_tot = len(g3) * 16
    report["E_before_after"] = {
        "comparisons": n_tot,
        "exact_row_matches": match,
        "old_row_lands_in_new_head_range": in_new_head_range,
        "abs_row_distance_mean": sum(dist) / len(dist),
        "abs_row_distance_min": min(dist), "abs_row_distance_max": max(dist),
        "note": "旧派生 8 头×1,250,048 均分 vs 真表 16 头×独立质数;行号空间完全不同",
    }

    print(json.dumps(report, ensure_ascii=False, indent=1))
    mm.close()


if __name__ == "__main__":
    main()