#!/usr/bin/env python3
"""③ 蒸馏标量表公共件:编辑实例上下文键、表读写、查表预测。

表形态设计(依据见 README.md):
- 键 = 编辑实例的 (深度 w, 左右各 w 字符上下文, op, 原片段, 修正片段) 的
  blake2b-8 哈希(64 位);深度 0 = 无上下文的「字对规则」层,深度 3 = 近逐字记忆层;
- 值 = 该键下教师 Δ 归因的均值(f32)+ 出现次数(u32);
- 查表预测:句对 Δ̂ = Σ 逐编辑 Δ̂ᵢ;每个编辑从最大深度逐级回退到 0,
  全部落空 → 该编辑贡献 0(未知不定案)。

二进制格式(v1,magic 8B "LFTAB01\0"):
  magic 8B | u32 n_entries | u32 max_depth
  n_entries × { u64 key(LE) | f32 mean_delta(LE) | u32 count(LE) } 按 key 升序
Rust 侧消费需同口径 blake2b(digest_size=8) 键——blake2 crate 可直接对齐。
"""
import difflib
import hashlib
import struct
from pathlib import Path

MAGIC = b"LFTAB01\x00"  # 8 字节(头部 magic 占满 8B)
MAX_DEPTH = 3  # 上下文窗口最大字符数(0..3 四级键)
ENTRY_FMT = struct.Struct("<QfI")  # key | mean_delta | count


def byte_spans_ok(src: str, edits: list) -> bool:
    """span 是否为 utf-8 字节口径且 src 片段对得上(对不上则由调用方换字符口径)。"""
    data = src.encode("utf-8")
    for e in edits:
        a, b = e["span"]
        if a < 0 or b > len(data) or data[a:b].decode("utf-8", "replace") != e.get("src", ""):
            return False
    return True


def span_char_bounds(src: str, a: int, b: int) -> tuple[int, int]:
    """utf-8 字节偏移 → 字符下标(边界安全;与 score_pairs 的偏移容错同口径)。"""
    data = src.encode("utf-8")
    ca = len(data[:a].decode("utf-8", "ignore"))
    cb = len(data[:b].decode("utf-8", "ignore"))
    return ca, cb


def edit_keys(src: str, edit: dict) -> list[tuple[int, int]]:
    """一个编辑实例的深度 **MAX_DEPTH..0** 键(查表从最深到最浅回退)。
    src 为原句,edit 带 utf-8 字节 span。"""
    a, b = edit["span"]
    ca, cb = span_char_bounds(src, a, b)
    op = {"S": "R"}.get(edit["op"], edit["op"])  # cscd 的 S 表替换 → R,统一口径
    src_text = edit.get("src", "")
    ref_text = edit.get("ref", "")
    keys = []
    for w in range(MAX_DEPTH, -1, -1):
        left = src[max(0, ca - w):ca]
        right = src[cb:cb + w]
        canonical = "\u0000".join((str(w), left, op, src_text, ref_text, right))
        h = hashlib.blake2b(canonical.encode("utf-8"), digest_size=8).digest()
        keys.append((struct.unpack("<Q", h)[0], w))
    return keys


def apply_single(src: str, edit: dict) -> str | None:
    """只应用一个编辑(字节偏移,失败退字符偏移)→ 隔离句;对不上返回 None。"""
    for encoding in ("utf-8", "utf-16-le"):
        try:
            data = bytearray(src.encode(encoding))
            a, b = edit["span"]
            if encoding == "utf-8":
                seg = data[a:b]
            else:
                seg = src[a:b].encode("utf-16-le")
            if seg.decode(encoding, "replace") != edit.get("src", ""):
                continue
            op = {"S": "R"}.get(edit["op"], edit["op"])
            if op not in ("R", "D", "I"):
                continue
            repl = {"R": edit["ref"].encode(encoding), "D": b"", "I": edit["ref"].encode(encoding)}[op]
            data[a:b] = repl
            return data.decode(encoding)
        except Exception:
            continue
    return None


def read_table(path: Path) -> dict[int, tuple[float, int]]:
    """读 LFTAB01 表 → {key: (mean_delta, count)}。"""
    blob = Path(path).read_bytes()
    if blob[:8] != MAGIC:
        raise ValueError(f"{path}: 非 LFTAB01 表")
    n, depth = struct.unpack_from("<II", blob, 8)
    out = {}
    off = 16
    for _ in range(n):
        key, mean, count = ENTRY_FMT.unpack_from(blob, off)
        out[key] = (mean, count)
        off += ENTRY_FMT.size
    if off != len(blob):
        raise ValueError(f"{path}: 尾部 {len(blob) - off} 字节未对齐(表损坏?)")
    return out


def write_table(path: Path, entries: dict[int, tuple[float, int]], max_depth: int = MAX_DEPTH) -> None:
    """entries: {key: (mean_delta, count)} → LFTAB01(按 key 升序)。"""
    ordered = sorted(entries.items())
    buf = bytearray(MAGIC)
    buf += struct.pack("<II", len(ordered), max_depth)
    for key, (mean, count) in ordered:
        buf += ENTRY_FMT.pack(key, mean, count)
    Path(path).write_bytes(bytes(buf))


def char_diffs(src_text: str, ref_text: str) -> list[dict]:
    """词组级替换 → 字级编辑分解(difflib 对齐)。

    评估侧缺口实测(gray380):未覆盖编辑全是词组级语法修正
    (「过分的喜欢→过分地喜欢」「而且是→反而是」),不在字级混淆对金集里。
    等长 1 字的 replace 块 → 单字替换(可命中字级表);其余保留为单子编辑
    (递归查表,查不到记 0)。返回 [{op, char_pos, src, ref}]。"""
    if src_text == ref_text:
        return []
    sm = difflib.SequenceMatcher(a=src_text, b=ref_text, autojunk=False)
    out = []
    pos = 0  # src_text 内字符下标
    for tag, i1, i2, j1, j2 in sm.get_opcodes():
        if tag == "equal":
            pos += i2 - i1
        elif tag == "replace" and (i2 - i1) == 1 and (j2 - j1) == 1:
            out.append({"op": "R", "char_pos": pos, "src": src_text[i1:i2], "ref": ref_text[j1:j2]})
            pos += 1
        elif tag == "delete":
            out.append({"op": "D", "char_pos": pos, "src": src_text[i1:i2], "ref": ""})
            pos += i2 - i1
        elif tag == "insert":
            out.append({"op": "I", "char_pos": pos, "src": "", "ref": ref_text[j1:j2]})
        else:  # 不等长 replace:整体单子编辑(字级对齐不可靠)
            out.append({"op": "R", "char_pos": pos, "src": src_text[i1:i2], "ref": ref_text[j1:j2]})
            pos += i2 - i1
    return out


def _sub_spans(src: str, edit: dict, subs: list[dict]) -> list[dict]:
    """把字级分解换回句内字节 span(子编辑可直接进 edit_keys)。"""
    a = edit["span"][0]
    frag = edit.get("src", "")
    base_char = len(src.encode("utf-8")[:a].decode("utf-8", "ignore"))
    out = []
    for s in subs:
        cp = base_char + s["char_pos"]
        sb = len(src.encode("utf-8")[:cp].decode("utf-8", "ignore"))
        eb = sb + len(s["src"].encode("utf-8"))
        out.append({"op": s["op"], "span": [sb, eb], "src": s["src"], "ref": s["ref"]})
    return out


def predict(table: dict[int, tuple[float, int]], src: str, edit: dict) -> float:
    """单编辑查表:深度 3→0 逐级回退;落空 → 词组级字级分解后求和;
    再落空返回 0.0(未知不定案)。"""
    for key, w in edit_keys(src, edit):
        if key in table:
            return table[key][0]
    # 词组级分解兜底(与直接命中同构时不分解,避免重复)
    frag_src, frag_ref = edit.get("src", ""), edit.get("ref", "")
    subs = char_diffs(frag_src, frag_ref)
    if len(subs) >= 2 or (len(subs) == 1 and (subs[0]["src"] != frag_src or subs[0]["ref"] != frag_ref)):
        total = 0.0
        for sub in _sub_spans(src, edit, subs):
            for key, _w in edit_keys(src, sub):
                if key in table:
                    total += table[key][0]
                    break
        return total
    return 0.0