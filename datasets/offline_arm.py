"""离线测评模式（文件臂）：任务包导出 + 厂商交付物回收解析（docs/EVAL_PROVIDERS.md §9）。

无 API 的审校产品（首个实例 QKCLAW）走「导出—交付—回收—解析」四步：
- 导出：gold 语料打包成 task.docx（每样本一段，前置「〈S:sid〉」锚点行）+
  task_manifest.json（benchmark@version、digest、sid↔文本映射）；
- 回收：厂商交付的批注版 .docx **原样封存**（sha256 记账，禁改写）；
- 解析：Word 修订（w:ins/w:del/rPrChange）+ 批注（w:comment + 锚点）提取成
  文档原始视图坐标下的提案；4 类审阅者署名即 w:author → type_map；
- 对齐：锚点 → 样本窗口 → 句内 offset；对不上降级段落级（located=False，
  span=整句，src/ref 留在 explanation，span 精度门如实计数）。

依赖仅标准库（zipfile + ElementTree），与测评中心 stdlib 口径一致。
"""
from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import re
import zipfile
import xml.etree.ElementTree as ET
from datetime import datetime, timezone
from pathlib import Path
from xml.sax.saxutils import escape

PARSER_VERSION = "trackchanges-v1"

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
W_TAG = lambda t: f"{{{W}}}{t}"  # noqa: E731

# 审阅者署名 → 提案 type（§9.3：署名直接落在 w:author，中英文站点两套）
TYPE_MAP = [
    ("字词与语病", "word"), ("语法", "word"), ("拼写", "word"), ("用词", "word"),
    ("格式标点数字", "format"), ("标点", "format"), ("数字", "format"), ("单位", "format"),
    ("参考文献", "reference"),
    ("待作者核实", "query"), ("Author Query", "query"),
    ("Language", "word"), ("Format", "format"), ("Punct", "format"),
    ("References", "reference"),
]

ANCHOR_RE = re.compile(r"〈S:(s[0-9a-f]{12})〉")
TAG_RE = re.compile(r"^\s*【(.+?)】")


def now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def sha256_bytes(data: bytes) -> str:
    return "sha256:" + hashlib.sha256(data).hexdigest()


def author_type(author: str) -> str:
    for needle, t in TYPE_MAP:
        if needle in (author or ""):
            return t
    return "unknown"


# ─────────────────────────────────────────────────────────────────────────────
# 导出：task.docx + manifest
# ─────────────────────────────────────────────────────────────────────────────

def _docx_xml(paragraph_texts: list[str]) -> bytes:
    ps = "".join(
        f"<w:p><w:r><w:t xml:space=\"preserve\">{escape(t)}</w:t></w:r></w:p>"
        for t in paragraph_texts
    )
    doc = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<w:document xmlns:w="{W}"><w:body>{ps}</w:body></w:document>'
    )
    ct = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
        "</Types>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
        "</Relationships>"
    )
    import io
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", ct)
        z.writestr("_rels/.rels", rels)
        z.writestr("word/document.xml", doc)
    return buf.getvalue()


def export_task_package(items: list[dict], *, benchmark: str, version: str,
                        digest: str, out_dir: Path, sent_id) -> dict:
    """gold items → task.docx + task_manifest.json。items: [{src, ...}]。"""
    out_dir.mkdir(parents=True, exist_ok=True)
    samples, paras = [], []
    for it in items:
        sid = it.get("id") or sent_id(it["src"])
        samples.append({"sid": sid, "text": it["src"]})
        paras.append(f"〈S:{sid}〉")
        paras.append(it["src"])
    docx = _docx_xml(paras)
    (out_dir / "task.docx").write_bytes(docx)
    manifest = {
        "kind": "langfixer-offline-task-package",
        "benchmark": benchmark, "version": version, "digest": digest,
        "exported_at": now_iso(),
        "parser_version": PARSER_VERSION,
        "n_samples": len(samples),
        "samples": samples,
        "task_docx_sha256": sha256_bytes(docx),
    }
    (out_dir / "task_manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=1), encoding="utf-8")
    return manifest


# ─────────────────────────────────────────────────────────────────────────────
# 解析：交付物 docx → 原始视图坐标的修订/批注（§9.3 实测口径）
# ─────────────────────────────────────────────────────────────────────────────

class _Walk:
    """document.xml 深度遍历：原始视图 = 普通 run + w:delText；w:ins 只进最终视图。"""

    def __init__(self):
        self.orig: list[str] = []          # 原始视图片段（拼接成 S）
        self.cursor = 0                    # 原始视图当前偏移
        self.para = -1
        self.events: list[dict] = []       # 修订事件（del/ins/rPrChange/批注锚）
        self.seq = 0                       # run 序号（del/ins 相邻配对判定）

    def add(self, text: str):
        self.orig.append(text)
        self.cursor += len(text)

    def walk_para(self, p):
        self.para += 1
        self._children(p)
        self.add("\n")

    def _children(self, el, in_ins=False):
        for ch in el:
            tag = ch.tag
            if tag == W_TAG("ins"):
                pos = self.cursor
                seq_before = self.seq
                txt = self._collect(ch, in_ins=True)
                self.events.append({"op": "I", "orig_pos": pos, "ref": txt,
                                    "author": ch.get(W_TAG("author"), ""),
                                    "para": self.para, "seq": seq_before})
            elif tag == W_TAG("del"):
                pos = self.cursor
                seq_before = self.seq
                txt = self._collect(ch, in_ins=in_ins, deltext=True)
                self.add(txt)  # 删除内容进原始视图
                self.events.append({"op": "D", "orig_pos": pos, "src": txt,
                                    "len": len(txt),
                                    "author": ch.get(W_TAG("author"), ""),
                                    "para": self.para, "seq": seq_before})
            elif tag == W_TAG("commentRangeStart"):
                self.events.append({"kind": "comment_start", "cid": ch.get(W_TAG("id")),
                                    "orig_pos": self.cursor, "para": self.para})
            elif tag == W_TAG("commentRangeEnd"):
                self.events.append({"kind": "comment_end", "cid": ch.get(W_TAG("id")),
                                    "orig_pos": self.cursor, "para": self.para})
            elif tag == W_TAG("rPrChange"):
                self.events.append({"kind": "format_rev", "orig_pos": self.cursor,
                                    "para": self.para})
            elif tag in (W_TAG("tab"),):
                self.add("\t")
            elif tag in (W_TAG("br"), W_TAG("cr")):
                self.add("\n")
            elif tag == W_TAG("t"):
                t = ch.text or ""
                self.seq += 1
                if not in_ins:
                    self.add(t)
            else:
                self._children(ch, in_ins=in_ins)

    def _collect(self, el, in_ins=False, deltext=False) -> str:
        out = []
        for ch in el.iter():
            if deltext and ch.tag == W_TAG("delText"):
                out.append(ch.text or "")
            elif not deltext and ch.tag == W_TAG("t"):
                out.append(ch.text or "")
        if in_ins:
            self.seq += 1
        return "".join(out)

    def text(self) -> str:
        return "".join(self.orig)


def parse_vendor_docx(data: bytes) -> dict:
    """交付物 .docx → {text, edits, comments, format_revisions}。

    坐标一律在**原始视图**（把修订全部拒绝后回到原文的文本流）；span 是原始视图
    全局偏移，样本归属由 align() 用任务包 manifest 完成。"""
    with zipfile.ZipFile(__import__("io").BytesIO(data)) as z:
        doc = ET.fromstring(z.read("word/document.xml"))
        comments_raw = {}
        if "word/comments.xml" in z.namelist():
            cx = ET.fromstring(z.read("word/comments.xml"))
            for c in cx.findall(W_TAG("comment")):
                txt = "".join(t.text or "" for t in c.iter(W_TAG("t")))
                comments_raw[c.get(W_TAG("id"))] = {
                    "author": c.get(W_TAG("author"), ""),
                    "date": c.get(W_TAG("date"), ""),
                    "text": txt.strip(),
                }
    body = doc.find(W_TAG("body"))
    w = _Walk()
    for el in body:
        if el.tag == W_TAG("p"):
            w.walk_para(el)
        elif el.tag == W_TAG("tbl"):
            for p in el.iter(W_TAG("p")):
                w.walk_para(p)
        else:
            w._children(el)
    S = w.text()

    # 修订事件 → 编辑提案：同段相邻 D+I 配对成替换（S），孤立为纯删/纯插
    edits: list[dict] = []
    ev = [e for e in w.events if "op" in e]
    i = 0
    while i < len(ev):
        e = ev[i]
        if e["op"] == "D" and i + 1 < len(ev):
            nxt = ev[i + 1]
            if (nxt["op"] == "I" and nxt["para"] == e["para"]
                    and nxt["seq"] - e["seq"] <= 1):
                edits.append({"op": "S", "span": [e["orig_pos"], e["orig_pos"] + e["len"]],
                              "src": e["src"], "ref": nxt["ref"], "author": e["author"]})
                i += 2
                continue
        if e["op"] == "D":
            edits.append({"op": "D", "span": [e["orig_pos"], e["orig_pos"] + e["len"]],
                          "src": e["src"], "ref": "", "author": e["author"]})
        else:
            edits.append({"op": "I", "span": [e["orig_pos"], e["orig_pos"]],
                          "src": "", "ref": e["ref"], "author": e["author"]})
        i += 1
    for ed in edits:
        ed["type"] = author_type(ed["author"])

    # 批注锚点 → 原始视图区间；正文 【类型】 前缀单列
    starts, ends, comments = {}, {}, []
    for e in w.events:
        if e.get("kind") == "comment_start":
            starts[e["cid"]] = e["orig_pos"]
        elif e.get("kind") == "comment_end":
            ends[e["cid"]] = e["orig_pos"]
    for cid, c in comments_raw.items():
        span = [starts.get(cid, 0), ends.get(cid, 0)]
        m = TAG_RE.match(c["text"])
        comments.append({"cid": cid, "span": span, "author": c["author"],
                         "tag": m.group(1) if m else "", "text": c["text"],
                         "type": author_type(c["author"])})
    # 批注理由挂到重叠的修订上（一条修订取首个重叠批注全文）
    for ed in edits:
        for c in comments:
            if c["span"][0] < ed["span"][1] and c["span"][1] > ed["span"][0]:
                ed.setdefault("explanation", c["text"])
                break
    format_revisions = [{"pos": e["orig_pos"], "para": e["para"]}
                        for e in w.events if e.get("kind") == "format_rev"]
    return {"text": S, "edits": edits, "comments": comments,
            "format_revisions": format_revisions,
            "authors": sorted({e["author"] for e in edits}
                              | {c["author"] for c in comments})}


# ─────────────────────────────────────────────────────────────────────────────
# 对齐：原始视图 → 样本句内坐标（锚点缺失/对不上 → 降级段落级）
# ─────────────────────────────────────────────────────────────────────────────

def align(parsed: dict, manifest: dict) -> dict:
    S = parsed["text"]
    by_sid = {m["sid"]: m["text"] for m in manifest["samples"]}
    anchors = [(m.start(), m.group(1)) for m in ANCHOR_RE.finditer(S)]
    windows = []  # (sid, win_start, win_end, local_base, located_by)
    for k, (pos, sid) in enumerate(anchors):
        if sid not in by_sid:
            continue
        win_start = pos + len(f"〈S:{sid}〉") + 1  # +1 = 锚点段落换行
        win_end = anchors[k + 1][0] if k + 1 < len(anchors) else len(S)
        win = S[win_start:win_end]
        text = by_sid[sid]
        idx = win.find(text)
        if idx >= 0:
            start = win_start + idx
            windows.append((sid, start, start + len(text), start, "exact"))
        elif difflib.SequenceMatcher(None, win.strip(), text).ratio() >= 0.9:
            windows.append((sid, win_start, win_end, win_start, "fuzzy"))
        else:
            windows.append((sid, win_start, win_end, win_start, "lost"))
    anchorless = not anchors

    rows: dict[str, dict] = {sid: {"proposals": [], "comments": [],
                                   "format_revisions": 0} for sid in by_sid}
    downgraded: list[dict] = []
    unattributed: list[dict] = []

    def find_window(pos: int):
        for win in windows:
            if win[1] <= pos <= win[2]:
                return win
        return None

    def to_sid(span: list) -> tuple[dict | None, list | None, dict | None]:
        win = find_window(span[0] if span[0] < len(S) else len(S) - 1)
        if win is None:
            return None, None, None
        sid, _, win_end, base, mode = win
        item = {"sid": sid, "text": by_sid[sid]}
        if mode == "exact":
            local = [span[0] - base, span[1] - base]
            return rows[sid], local, None
        # fuzzy/lost：段落级降级——span=整句，原文/建议留在 explanation 侧
        local = [0, len(by_sid[sid])]
        return rows[sid], local, {"sid": sid, "mode": mode, "span": span}

    for ed in parsed["edits"]:
        row, local, down = to_sid(ed["span"])
        rec = {"op": ed["op"], "original": ed["src"], "correction": ed["ref"],
               "author": ed["author"], "type": ed["type"],
               "explanation": ed.get("explanation", "")}
        if row is None:
            unattributed.append({**rec, "span_doc": ed["span"]})
        else:
            rec["span"] = local
            rec["located"] = down is None
            row["proposals"].append(rec)
            if down:
                downgraded.append({**down, "op": ed["op"], "src": ed["src"],
                                   "ref": ed["ref"]})
    for c in parsed["comments"]:
        row, local, down = to_sid(c["span"])
        rec = {**c, "span_doc": c["span"]}
        if row is None:
            unattributed.append(rec)
        else:
            rec["span"] = local
            row["comments"].append(rec)
    for fr in parsed["format_revisions"]:
        win = find_window(fr["pos"])
        if win:
            rows[win[0]]["format_revisions"] += 1
        else:
            unattributed.append({"kind": "format_rev", "span_doc": [fr["pos"], fr["pos"]]})
    return {"rows": rows, "downgraded": downgraded, "unattributed": unattributed,
            "anchorless": anchorless,
            "n_windows": len(windows), "n_samples": len(by_sid)}


def offline_fingerprint(manifest_digest: str, artifact_sha: str) -> str:
    """缓存键端点指纹：gold digest × 交付物 digest × 解析器版本（解析器变更 = 端点
    变更，同「新端点首跑禁缓存」门）。"""
    h = hashlib.sha256(f"{manifest_digest}|{artifact_sha}|{PARSER_VERSION}".encode())
    return "off-" + h.hexdigest()[:12]


# ─────────────────────────────────────────────────────────────────────────────
# selftest：合成 roundtrip + 真实样张解析（--parse <docx>）
# ─────────────────────────────────────────────────────────────────────────────

def _selftest_fixture_docx() -> bytes:
    """构造一份「交付物」：三句（锚点+正文），含替换/纯删/纯插修订 + 两条批注。"""
    s1, s2, s3 = "他作天很冷。", "今天晴，会议取消的。", "会议将举行。"
    import io
    p = []
    def esc(t):
        return escape(t)
    # 句1：作→做 替换（del+ins），批注【错别字】
    p.append('<w:p><w:r><w:t xml:space="preserve">〈S:s' + "1" * 12 + '〉</w:t></w:r></w:p>')
    p.append('<w:p>'
             '<w:commentRangeStart w:id="1"/>'
             '<w:r><w:t xml:space="preserve">他</w:t></w:r>'
             '<w:del w:id="1" w:author="编辑助手-字词与语病"><w:r><w:delText>作</w:delText></w:r></w:del>'
             '<w:ins w:id="2" w:author="编辑助手-字词与语病"><w:r><w:t>做</w:t></w:r></w:ins>'
             '<w:r><w:t xml:space="preserve">天很冷。</w:t></w:r>'
             '<w:commentRangeEnd w:id="1"/>'
             '<w:r><w:commentReference w:id="1"/></w:r></w:p>')
    # 句2：纯删 句尾「的」；rPrChange 格式修订一处
    p.append('<w:p><w:r><w:t xml:space="preserve">〈S:s' + "2" * 12 + '〉</w:t></w:r></w:p>')
    p.append('<w:p>'
             '<w:r><w:t xml:space="preserve">今天晴，会议取消</w:t></w:r>'
             '<w:del w:id="3" w:author="编辑助手-格式标点数字"><w:r><w:delText>的</w:delText></w:r></w:del>'
             '<w:r><w:rPr><w:rPrChange w:author="编辑助手-格式标点数字"><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr>'
             '<w:t xml:space="preserve">。</w:t></w:r></w:p>')
    # 句3：纯插「，请准时」在句尾，批注【核对】属待作者核实
    p.append('<w:p><w:r><w:t xml:space="preserve">〈S:s' + "3" * 12 + '〉</w:t></w:r></w:p>')
    p.append('<w:p>'
             '<w:r><w:t xml:space="preserve">会议将举行</w:t></w:r>'
             '<w:commentRangeStart w:id="2"/>'
             '<w:ins w:id="4" w:author="编辑助手-待作者核实"><w:r><w:t>，请准时</w:t></w:r></w:ins>'
             '<w:r><w:t xml:space="preserve">。</w:t></w:r>'
             '<w:commentRangeEnd w:id="2"/>'
             '<w:r><w:commentReference w:id="2"/></w:r></w:p>')
    doc = f'<?xml version="1.0"?><w:document xmlns:w="{W}"><w:body>{"".join(p)}</w:body></w:document>'
    com = ('<?xml version="1.0"?><w:comments xmlns:w="' + W + '">'
           '<w:comment w:id="1" w:author="编辑助手-字词与语病">'
           '<w:p><w:r><w:t>【错别字】“作”应为“做”</w:t></w:r></w:p></w:comment>'
           '<w:comment w:id="2" w:author="编辑助手-待作者核实">'
           '<w:p><w:r><w:t>【核对】请作者确认时间表述</w:t></w:r></w:p></w:comment>'
           '</w:comments>')
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>')
        z.writestr("word/document.xml", doc)
        z.writestr("word/comments.xml", com)
    return buf.getvalue()


def selftest() -> int:
    import tempfile
    sid1, sid2, sid3 = "s" + "1" * 12, "s" + "2" * 12, "s" + "3" * 12
    items = [{"src": "他作天很冷。", "id": sid1},
             {"src": "今天晴，会议取消的。", "id": sid2},
             {"src": "会议将举行。", "id": sid3}]
    with tempfile.TemporaryDirectory() as td:
        manifest = export_task_package(
            items, benchmark="t", version="v1", digest="sha256:x",
            out_dir=Path(td), sent_id=lambda s: "s" + hashlib.sha256(s.encode()).hexdigest()[:12])
        # 导出文档的原始视图必须还原为「锚点行+原文」交错文本
        parsed_export = parse_vendor_docx((Path(td) / "task.docx").read_bytes())
        assert manifest["n_samples"] == 3
        assert "他作天很冷。" in parsed_export["text"], parsed_export["text"]

        parsed = parse_vendor_docx(_selftest_fixture_docx())
        S = parsed["text"]
        assert S.count("他作天很冷。") == 1, S      # 原始视图回到原文
        res = align(parsed, manifest)
        r1, r2, r3 = res["rows"][sid1], res["rows"][sid2], res["rows"][sid3]
        assert len(r1["proposals"]) == 1 and r1["proposals"][0]["op"] == "S", r1
        assert r1["proposals"][0]["span"] == [1, 2], r1["proposals"]
        assert r1["proposals"][0]["correction"] == "做"
        assert r1["proposals"][0]["explanation"].startswith("【错别字】")
        assert r1["proposals"][0]["located"] is True
        assert r1["proposals"][0]["type"] == "word"
        assert len(r2["proposals"]) == 1 and r2["proposals"][0]["op"] == "D", r2
        assert r2["proposals"][0]["span"] == [8, 9], r2["proposals"]
        assert r2["format_revisions"] == 1, r2       # rPrChange 格式修订计数
        assert len(r3["proposals"]) == 1 and r3["proposals"][0]["op"] == "I", r3
        assert r3["proposals"][0]["span"] == [5, 5], r3["proposals"]
        assert r3["comments"] and r3["comments"][0]["type"] == "query"
        assert not res["downgraded"] and not res["unattributed"], res
        # 交付物正文与 manifest 原文对不上（厂商整段重写）→ 该句提案降级段落级
        broken_samples = [dict(s) for s in manifest["samples"]]
        broken_samples[0]["text"] = "他坐天很冷。"
        broken = align(parse_vendor_docx(_selftest_fixture_docx()),
                       {**manifest, "samples": broken_samples})
        b1 = broken["rows"][sid1]["proposals"][0]
        assert b1["located"] is False and b1["span"] == [0, 6], broken["rows"][sid1]
        assert broken["downgraded"], broken
        print("offline_arm selftest: OK"
              "（roundtrip 3 句 / S+D+I 配对、批注理由、rPrChange 计数、段落级降级均通过）")
    return 0


def main():
    ap = argparse.ArgumentParser(description="离线测评文件臂（docs/EVAL_PROVIDERS.md §9）")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--parse", metavar="DOCX", help="解析交付物 .docx 并打印提案统计")
    ap.add_argument("--manifest", metavar="JSON", help="配合 --parse 的任务包 manifest")
    args = ap.parse_args()
    if args.selftest:
        raise SystemExit(selftest())
    if args.parse:
        parsed = parse_vendor_docx(Path(args.parse).read_bytes())
        print(f"原始视图 {len(parsed['text'])} 字；修订 {len(parsed['edits'])} 处；"
              f"批注 {len(parsed['comments'])} 条；格式修订 {len(parsed['format_revisions'])} 处")
        print("审阅者署名:", parsed["authors"])
        for e in parsed["edits"][:10]:
            print("  ", e["op"], e["span"], repr(e["src"]), "->", repr(e["ref"]),
                  "|", e["type"], "|", e["author"])
        for c in parsed["comments"][:10]:
            print("  comment", c["span"], c["type"], "|", c["author"], "|", c["text"][:60])
        if args.manifest:
            manifest = json.loads(Path(args.manifest).read_text(encoding="utf-8"))
            res = align(parsed, manifest)
            print(f"对齐：窗口 {res['n_windows']}/{res['n_samples']}，降级 {len(res['downgraded'])}，"
                  f"未归属 {len(res['unattributed'])}")
        return 0
    ap.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
