#!/usr/bin/env python3
"""测试集 registry：封存物（manifest）+ digest 内容寻址 + 逐句稳定 id（设计见
docs/EVAL_PROVIDERS.md §3）。

一个测试集版本 = `registry/<name>.<vN>.json` manifest（发版即封存，旧版永不删）
+ 句 id 侧表 `registry/<name>.<vN>.ids.json`（逐句内容哈希，supersedes 链据此
给出句级 diff）。manifest 的 digest 是版本真身，`vN` 只是别名：eval_server 的
`load_gold` 每次先按 manifest 校验 gold 内容哈希，不符即拒跑（sig15「历史数字
作废」型事故的机制堵点，E1）。

句 id：`s + sha256(src)[:12]`——按内容哈希，重排/重铸不变；同一 src 在任何
版本里 id 相同，句级 diff 才谈得上「新增/修订/删除」。修订 = 同 id、编辑哈希
不同（同句改了标注）；删除 = 旧版 id 不在新版。

digest 用 canonical JSON（sort_keys + 紧凑分隔符）对**解析后的 items** 计算，
不用 gold 文件原始字节——builder 输出的空白/缩进抖动不算内容变化；复算方
（含 CI 的 mjs）一律 shell 调本库/registry_tool，不在别处复刻哈希算法。

用法（人侧见 registry_tool.py；代码侧）：
    import gold_registry as G
    m = G.resolve("cscd")                 # 当前版 manifest（缺失抛 RegistryError）
    G.verify_digest(m)                    # E1：gold 内容必须与 digest 一致
"""
from __future__ import annotations

import hashlib
import json
import re
import sys
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
REGISTRY_DIR = HERE / "registry"
# 去污染块表唯一入口（feature-model/prepare_l3_pool）；gold 源句必须已在块表中
REPO = HERE.parent

_VERSION_RE = re.compile(r"^v([1-9][0-9]*)$")


class RegistryError(RuntimeError):
    """封存物缺失 / digest 不符 / 计数不符——一切「量具拒绝运行」的统一出口。"""


def now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def canonical(obj) -> str:
    # 数值均为整数 span 与字符串，任何语言按同规则可复算（但不许复刻实现）
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def _h12(obj) -> str:
    return hashlib.sha256(canonical(obj).encode("utf-8")).hexdigest()[:12]


def sent_id(src: str) -> str:
    return "s" + hashlib.sha256(src.encode("utf-8")).hexdigest()[:12]


def edit_h(item: dict) -> str:
    """句的编辑内容哈希：修订（同句改标注）据此在句级 diff 里显形。"""
    return _h12(item.get("edits") or [])


def digest_of(items: list) -> str:
    return "sha256:" + hashlib.sha256(canonical(items).encode("utf-8")).hexdigest()


def digest8(digest: str) -> str:
    """缓存键用的短哈希（8 hex）。"""
    return digest.split(":", 1)[-1][:8]


def counts_of(items: list) -> dict:
    return {
        "n_sentences": len(items),
        "n_gold_sentences": sum(1 for it in items if it.get("edits")),
        "n_gold_edits": sum(len(it.get("edits") or []) for it in items),
    }


def splits_of(items: list) -> list:
    return sorted({it["split"] for it in items if it.get("split")})


def load_items(gold_path: str | Path) -> list:
    return json.loads(Path(gold_path).read_text(encoding="utf-8"))


def gold_path_of(manifest: dict) -> Path:
    """manifest.gold_file：绝对路径直用；相对按 datasets/ 解析。"""
    p = Path(manifest["gold_file"])
    return p if p.is_absolute() else HERE / p


def manifest_path(name: str, version: str) -> Path:
    return REGISTRY_DIR / f"{name}.{version}.json"


def versions_of(name: str) -> list:
    if not REGISTRY_DIR.exists():
        return []
    out = []
    for p in REGISTRY_DIR.glob(f"{name}.v*.json"):
        m = _VERSION_RE.match(p.stem.split(".", 1)[1]) if "." in p.stem else None
        if m:
            out.append(int(m.group(1)))
    return sorted(out)


def all_names() -> list:
    if not REGISTRY_DIR.exists():
        return []
    names = set()
    for p in REGISTRY_DIR.glob("*.v*.json"):
        if "." in p.stem:
            names.add(p.stem.split(".", 1)[0])
    return sorted(names)


def read_manifest(name: str, version: str) -> dict:
    p = manifest_path(name, f"v{version}" if not str(version).startswith("v") else version)
    if not p.exists():
        raise RegistryError(f"manifest 不存在: {p.name}（registry 缺该版本；"
                            f"若是历史 gold 未封存，先跑 datasets/registry_tool.py backfill）")
    return json.loads(p.read_text(encoding="utf-8"))


def resolve(name: str, version: str | None = None) -> dict:
    """当前版 = 最大 vN；显式 version（"vN"/N）则取指定版。缺失抛 RegistryError。"""
    vs = versions_of(name)
    if not vs:
        hint = "（若是历史 gold 未封存，先跑 datasets/registry_tool.py backfill）"
        raise RegistryError(f"registry 中没有 {name} 的任何版本{hint}")
    if version is None:
        n = vs[-1]
    else:
        m = _VERSION_RE.match(str(version))
        n = int(m.group(1)) if m else int(str(version))
        if n not in vs:
            raise RegistryError(f"registry 中 {name} 无 v{n}（已有 {['v%d' % v for v in vs]}）")
    return read_manifest(name, f"v{n}")


def verify_digest(manifest: dict) -> list:
    """E1：重算 gold 内容 digest + 计数，与 manifest 逐项核对。返回不符列表。"""
    items = load_items(gold_path_of(manifest))
    problems = []
    got = digest_of(items)
    if got != manifest["digest"]:
        problems.append(f"digest 不符：gold 实算 {got} ≠ manifest {manifest['digest']}"
                        f"（{manifest['name']}@{manifest['version']}；gold 被替换或未发版"
                        f"改动——历史数字作废，先重新发版）")
    for k, v in counts_of(items).items():
        if manifest.get(k) != v:
            problems.append(f"计数不符：{k} 实算 {v} ≠ manifest {manifest.get(k)}")
    return problems


def _ids_path(name: str, version: str) -> Path:
    return REGISTRY_DIR / f"{name}.{version}.ids.json"


def build_ids(items: list) -> list:
    return [{"id": sent_id(it["src"]), "h": edit_h(it)} for it in items]


def verify(manifest: dict) -> list:
    """完整校验：digest/计数 + 句 id 侧表与 gold 一致。"""
    problems = verify_digest(manifest)
    items = load_items(gold_path_of(manifest))
    p = _ids_path(manifest["name"], manifest["version"])
    if not p.exists():
        problems.append(f"句 id 侧表缺失: {p.name}")
    elif json.loads(p.read_text(encoding="utf-8")) != build_ids(items):
        problems.append(f"句 id 侧表与 gold 内容不一致: {p.name}")
    return problems


def diff_ids(ids_a: list, ids_b: list) -> dict:
    """句级 diff（纯函数）：added=新版新增句，removed=删除句，changed=修订句。"""
    a = {e["id"]: e["h"] for e in ids_a}
    b = {e["id"]: e["h"] for e in ids_b}
    added = sorted(set(b) - set(a))
    removed = sorted(set(a) - set(b))
    changed = sorted(i for i in set(a) & set(b) if a[i] != b[i])
    return {"added": added, "removed": removed, "changed": changed,
            "n_added": len(added), "n_removed": len(removed), "n_changed": len(changed)}


def sentence_diff(name: str, vA: str, vB: str) -> dict:
    pA, pB = _VERSION_RE.search(str(vA)), _VERSION_RE.search(str(vB))
    if not (pA and pB):
        raise RegistryError("版本号须为 vN / N")
    a = json.loads(_ids_path(name, f"v{pA.group(1)}").read_text(encoding="utf-8"))
    b = json.loads(_ids_path(name, f"v{pB.group(1)}").read_text(encoding="utf-8"))
    out = diff_ids(a, b)
    out.update({"name": name, "from": f"v{pA.group(1)}", "to": f"v{pB.group(1)}"})
    return out


def superseded_by(name: str, digest: str) -> str | None:
    """报告指纹已被后续版本取代时，给出取代它的版本号；否则 None。"""
    vs = versions_of(name)
    chain = []
    for n in vs:
        try:
            chain.append(read_manifest(name, f"v{n}"))
        except (RegistryError, json.JSONDecodeError):
            continue
    idx = next((i for i, m in enumerate(chain) if m["digest"] == digest), None)
    if idx is None:
        # 指纹不属于任何已发版本：若当前版存在且不同，也算被取代
        return chain[-1]["version"] if chain else None
    if idx == len(chain) - 1:
        return None
    nxt = next((m for m in chain[idx + 1:] if m.get("supersedes") == chain[idx]["version"]),
               chain[-1])
    return nxt["version"]


def _decon_check(items: list, lang: str) -> dict:
    """去污染块表门：zh gold 源句应全部在块表内（制毒检测）。en 集 n/a。"""
    if lang != "zh":
        return {"blocklist": "n/a", "in_blocklist": 0, "total": len(items), "pass": True}
    block = None
    src_dir = str(REPO / "feature-model")
    added = src_dir not in sys.path
    try:
        if added:
            sys.path.insert(0, src_dir)
        import prepare_l3_pool as P  # noqa: PLC0415
        block = P.load_blocklist()
    except Exception as e:  # noqa: BLE001
        return {"blocklist": f"unknown({type(e).__name__})", "in_blocklist": None,
                "total": len(items), "pass": None}
    finally:
        if added and src_dir in sys.path:
            sys.path.remove(src_dir)
    hit = sum(1 for it in items if it.get("src") in block)
    return {"blocklist": "feature-model/prepare_l3_pool.load_blocklist",
            "in_blocklist": hit, "total": len(items), "pass": hit == len(items)}


def write_ids(name: str, version: str, items: list) -> Path:
    REGISTRY_DIR.mkdir(parents=True, exist_ok=True)
    p = _ids_path(name, version)
    p.write_text(json.dumps(build_ids(items), ensure_ascii=False, indent=0) + "\n",
                 encoding="utf-8")
    return p


# ── 送检（厂商曝光）台账 ────────────────────────────────────────────────
# manifest 发版即封存不可追加，曝光登记走侧表 append-only（与句 id 侧表同族）。
# 纪律：盲测料送检即对厂商完全曝光，用一轮永不复用打分；台账是轮换/退役的依据。


def _exposure_path(name: str, version: str) -> Path:
    return REGISTRY_DIR / f"{name}.{version}.exposure.json"


def list_exposures(name: str, version: str | None = None) -> list:
    """某 bench 版本的送检台账（bench 不存在抛 RegistryError；没送过 = []）。"""
    m = resolve(name, version)
    p = _exposure_path(m["name"], m["version"])
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else []


def record_exposure(name: str, vendor: str, *, version: str | None = None,
                    batch: str = "", note: str = "") -> dict:
    """登记一批料已送 vendor；同 vendor+batch 重登拒（防双计），bench 缺失拒。"""
    vendor = (vendor or "").strip()
    if not vendor:
        raise RegistryError("vendor 不能为空")
    m = resolve(name, version)
    p = _exposure_path(m["name"], m["version"])
    entries = json.loads(p.read_text(encoding="utf-8")) if p.exists() else []
    if any(e["vendor"] == vendor and e.get("batch") == batch for e in entries):
        raise RegistryError(f"重复登记: {name}@{m['version']} vendor={vendor} "
                            f"batch={batch or '-'}（台账已有此送检批次）")
    entry = {"vendor": vendor, "at": now_iso(), "batch": batch, "note": note,
             "version": m["version"], "digest8": digest8(m["digest"])}
    entries.append(entry)
    p.write_text(json.dumps(entries, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return entry


def seal(name: str, gold_file: str, lang: str, beta: float, *,
         version: str | None = None, supersedes: str | None = "auto",
         source: str = "", builder: str = "", arms_banned: list | None = None,
         provider_contamination: str = "", notes: str = "") -> dict:
    """发版：从当前 gold 生成 vN manifest + 句 id 侧表并落盘（旧版不动）。"""
    items = load_items(gold_file)
    if version is None:
        n = (versions_of(name) or [0])[-1] + 1
        version = f"v{n}"
    if not _VERSION_RE.match(version):
        raise RegistryError(f"非法版本号: {version}")
    if manifest_path(name, version).exists():
        raise RegistryError(f"manifest 已存在，不许覆盖: {manifest_path(name, version).name}"
                            f"（发版即封存；要改请发新版本）")
    if supersedes == "auto":
        prev = versions_of(name)
        supersedes = f"v{prev[-1]}" if prev else None
    gold_file = str(gold_file)
    if Path(gold_file).is_absolute():
        gold_file = Path(gold_file).name  # manifest 须保持仓库相对可移植
    manifest = {
        "name": name,
        "version": version,
        "supersedes": supersedes,
        "gold_file": gold_file,
        "digest": digest_of(items),
        "ids_file": f"{name}.{version}.ids.json",
        **counts_of(items),
        "lang": lang,
        "beta": beta,
        "splits": splits_of(items),
        "provenance": {"source": source, "builder": builder, "built": now_iso()},
        "decon": _decon_check(items, lang),
        "sentence_ids": "stable",
        "arms_banned": arms_banned or [],
        "provider_contamination": provider_contamination,
        "notes": notes,
    }
    problems = verify_digest(manifest)
    if problems:
        raise RegistryError("封存自检失败: " + "；".join(problems))
    write_ids(name, version, items)
    p = manifest_path(name, version)
    p.write_text(json.dumps(manifest, ensure_ascii=False, sort_keys=True, indent=2) + "\n",
                 encoding="utf-8")
    return manifest
