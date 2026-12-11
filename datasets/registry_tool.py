#!/usr/bin/env python3
"""测试集 registry 人侧 CLI（实现 docs/EVAL_PROVIDERS.md §3 / R01-R04 泳道）。

用法：
  python3 registry_tool.py list                     # registry 总览
  python3 registry_tool.py current cscd             # 打印当前版 manifest
  python3 registry_tool.py backfill [--name cscd]   # 对 BENCHMARKS 既有 gold 封存 v1
  python3 registry_tool.py verify [--all | --name cscd [--version v1]] [--json]
  python3 registry_tool.py diff cscd v1 v2          # supersedes 句级 diff
  python3 registry_tool.py seal --name x --gold x_gold.json --lang zh --beta 1.0 ...

verify 退出码：0=全部通过；1=有 digest/计数不符（E1，量具拒跑）；2=registry 缺失。
CI 的 tools/check-registry-digests.mjs 即 shell 调本工具（digest 算法单一来源）。
注：zh 的去污染门走 feature-model 导入链（需 pypinyin）；用
`datasets/.venv/bin/python3` 跑 backfill/seal，普通 python3 下 decon 记 unknown（不致命）。
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import gold_registry as G  # noqa: E402


def _git_short() -> str:
    try:
        r = subprocess.run(["git", "-C", str(G.REPO), "rev-parse", "--short", "HEAD"],
                           capture_output=True, text=True, timeout=5)
        return r.stdout.strip() or "unknown"
    except Exception:  # noqa: BLE001
        return "unknown"


def _benchmarks() -> dict:
    import eval_server as E  # noqa: PLC0415（fastapi 只在 build_app 内 import，此处安全）
    return E.BENCHMARKS


def cmd_list(_args) -> int:
    names = G.all_names()
    if not names:
        print("registry 为空（datasets/registry/ 无 manifest；先跑 backfill）")
        return 2
    print(f"{'name':<10} {'current':<8} {'digest8':<9} {'句':>5} {'gold编辑':>7} "
          f"{'decon':<6} {'contam':<9} {'送检过':<14} arms_banned")
    for name in names:
        try:
            m = G.resolve(name)
        except G.RegistryError as e:
            print(f"{name:<10} 损坏: {e}")
            continue
        decon = m.get("decon", {}).get("pass")
        decon_s = {True: "pass", False: "FAIL", None: "?"}[decon]
        try:
            vend = ",".join(sorted({e["vendor"] for e in G.list_exposures(name)})) or "-"
        except G.RegistryError:
            vend = "-"
        print(f"{name:<10} {m['version']:<8} {G.digest8(m['digest']):<9} "
              f"{m['n_sentences']:>5} {m['n_gold_edits']:>7} {decon_s:<6} "
              f"{m.get('provider_contamination') or '-':<9} {vend:<14} "
              f"{','.join(m.get('arms_banned') or []) or '-'}")
    return 0


def cmd_current(args) -> int:
    try:
        m = G.resolve(args.name, args.version)
    except G.RegistryError as e:
        print(f"错误: {e}", file=sys.stderr)
        return 1
    print(json.dumps(m, ensure_ascii=False, indent=2))
    return 0


def cmd_backfill(args) -> int:
    benches = _benchmarks()
    names = [args.name] if args.name else list(benches)
    commit = _git_short()
    sealed, skipped, failed = [], [], []
    for name in names:
        if name not in benches:
            print(f"跳过 {name}: 不在 BENCHMARKS 注册表（新数据集请用 seal）")
            skipped.append(name)
            continue
        spec = benches[name]
        gp = HERE / spec["file"]
        if not gp.exists():
            print(f"失败 {name}: gold 文件不存在 {gp}")
            failed.append(name)
            continue
        if G.versions_of(name):
            print(f"跳过 {name}: 已封存 {['v%d' % v for v in G.versions_of(name)]}"
                  f"（发版即封存，不回填）")
            skipped.append(name)
            continue
        # midu：源为 2022 初赛伪数据人工修正版，provider 污染风险按版本如实标
        contam = "possible" if name == "midu" else ""
        try:
            m = G.seal(
                name, str(gp), spec["lang"], spec["beta"],
                source="git 现存 gold 封存（backfill）",
                builder=f"registry_tool backfill @{commit}",
                provider_contamination=contam,
                notes=f"第一批 registry 建立时自 {spec['file']} 封存；splits={spec['splits']}",
            )
            extra = ""
            if sorted(m["splits"]) != sorted(spec["splits"]):
                extra = f"  ⚠ splits 与 BENCHMARKS 不一致: {m['splits']}"
            dc = m["decon"]
            print(f"封存 {name}@{m['version']} digest={G.digest8(m['digest'])} "
                  f"句={m['n_sentences']} gold编辑={m['n_gold_edits']} "
                  f"decon={dc['pass']}{extra}")
            sealed.append(name)
        except G.RegistryError as e:
            print(f"失败 {name}: {e}")
            failed.append(name)
    print(f"\nbackfill 完成：封存 {len(sealed)}，跳过 {len(skipped)}，失败 {len(failed)}")
    return 1 if failed else 0


def _iter_manifests(args):
    if args.all:
        for name in G.all_names():
            for v in G.versions_of(name):
                yield G.read_manifest(name, f"v{v}")
    elif args.name:
        yield G.resolve(args.name, args.version)
    else:
        for name in G.all_names():
            yield G.resolve(name)  # 默认 = 各集当前版


def cmd_verify(args) -> int:
    results, fatal = [], None
    try:
        for m in _iter_manifests(args):
            problems = G.verify(m)
            results.append({"name": m["name"], "version": m["version"],
                            "digest8": G.digest8(m["digest"]),
                            "ok": not problems, "problems": problems})
    except G.RegistryError as e:
        fatal = str(e)
    if args.json:
        print(json.dumps({"results": results, "error": fatal}, ensure_ascii=False, indent=2))
    else:
        if fatal:
            print(f"错误: {fatal}", file=sys.stderr)
            return 2
        bad = 0
        for r in results:
            mark = "OK  " if r["ok"] else "FAIL"
            print(f"{mark} {r['name']}@{r['version']} digest8={r['digest8']}")
            for p in r["problems"]:
                bad += 1
                print(f"     - {p}")
        n_bad = sum(1 for r in results if not r["ok"])
        print(f"\nverify：{len(results) - n_bad}/{len(results)} 通过")
        return 1 if n_bad else 0
    return 2 if fatal else (1 if any(not r["ok"] for r in results) else 0)


def cmd_diff(args) -> int:
    try:
        d = G.sentence_diff(args.name, args.vA, args.vB)
        itemsA = G.load_items(G.gold_path_of(G.resolve(args.name, args.vA)))
        itemsB = G.load_items(G.gold_path_of(G.resolve(args.name, args.vB)))
        src_a = {G.sent_id(it["src"]): it["src"] for it in itemsA}
        src_b = {G.sent_id(it["src"]): it["src"] for it in itemsB}
    except G.RegistryError as e:
        print(f"错误: {e}", file=sys.stderr)
        return 1
    print(f"{d['name']} {d['from']} → {d['to']}："
          f"新增 {d['n_added']}，修订 {d['n_changed']}，删除 {d['n_removed']}")
    for label, ids, srcs in (("新增", d["added"], src_b), ("修订", d["changed"], src_b),
                             ("删除", d["removed"], src_a)):
        for sid in ids[:20]:
            print(f"  {label} {sid}  {srcs.get(sid, '')[:60]}")
        if len(ids) > 20:
            print(f"  {label} … 其余 {len(ids) - 20} 条")
    return 0


def cmd_expose(args) -> int:
    try:
        e = G.record_exposure(args.name, args.vendor, version=args.version,
                              batch=args.batch, note=args.note)
    except G.RegistryError as ex:
        print(f"错误: {ex}", file=sys.stderr)
        return 1
    print(json.dumps(e, ensure_ascii=False, indent=2))
    return 0


def cmd_exposed(args) -> int:
    try:
        entries = G.list_exposures(args.name, args.version)
    except G.RegistryError as e:
        print(f"错误: {e}", file=sys.stderr)
        return 1
    print(json.dumps(entries, ensure_ascii=False, indent=2))
    return 0


def cmd_selftest(_args) -> int:
    """合成自检（临时 registry，不碰真库）：曝光侧表登记/查重/缺仓拒登/封存物不动。"""
    import tempfile
    with tempfile.TemporaryDirectory() as td:
        gold = Path(td) / "g.json"
        gold.write_text(json.dumps([{"src": "他坐天很冷。", "split": "t", "edits": []}],
                                   ensure_ascii=False), encoding="utf-8")
        orig, orig_here = G.REGISTRY_DIR, G.HERE
        G.REGISTRY_DIR, G.HERE = Path(td) / "reg", Path(td)
        try:
            m = G.seal("tbench", str(gold), "en", 1.0, source="selftest")
            assert m["version"] == "v1", m["version"]
            assert G.list_exposures("tbench") == []
            e1 = G.record_exposure("tbench", "midu", batch="r1")
            assert e1["digest8"] == G.digest8(m["digest"]), e1
            G.record_exposure("tbench", "fung", batch="r1")
            assert len(G.list_exposures("tbench")) == 2
            try:  # 同 vendor+batch 重登 = 拒
                G.record_exposure("tbench", "midu", batch="r1")
                raise AssertionError("重复登记应拒")
            except G.RegistryError:
                pass
            try:  # 不存在的 bench 拒登（防错别字凭空建台账）
                G.record_exposure("nosuch", "x")
                raise AssertionError("缺 bench 应拒")
            except G.RegistryError:
                pass
            mp = G.manifest_path("tbench", "v1")
            before = mp.read_bytes()
            G.record_exposure("tbench", "qk", batch="r2")
            assert mp.read_bytes() == before, "曝光登记不得改动已封存 manifest"
            # 侧表命名不得被 versions_of 误匹配
            assert G.versions_of("tbench") == [1], G.versions_of("tbench")
        finally:
            G.REGISTRY_DIR, G.HERE = orig, orig_here
    print("registry_tool selftest: OK（曝光侧表登记/查重/拒登/manifest 不动/命名不串）")
    return 0


def cmd_seal(args) -> int:
    gp = HERE / args.gold
    if not gp.exists():
        print(f"错误: gold 不存在 {gp}", file=sys.stderr)
        return 1
    banned = [x for x in (args.arms_banned or "").split(",") if x]
    try:
        m = G.seal(args.name, str(gp), args.lang, args.beta, version=args.version,
                   supersedes=args.supersedes, source=args.source,
                   builder=args.builder or f"registry_tool seal @{_git_short()}",
                   arms_banned=banned, provider_contamination=args.provider_contamination,
                   notes=args.notes)
    except G.RegistryError as e:
        print(f"错误: {e}", file=sys.stderr)
        return 1
    print(json.dumps(m, ensure_ascii=False, indent=2))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="测试集 registry 工具（封存/校验/diff）")
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list", help="registry 总览")
    p = sub.add_parser("current", help="打印 manifest")
    p.add_argument("name")
    p.add_argument("--version")
    p = sub.add_parser("backfill", help="对 BENCHMARKS 既有 gold 封存 v1")
    p.add_argument("--name")
    p = sub.add_parser("verify", help="digest/计数/id 侧表校验（CI 入口）")
    p.add_argument("--name")
    p.add_argument("--version")
    p.add_argument("--all", action="store_true", help="全部版本（不止当前版）")
    p.add_argument("--json", action="store_true")
    p = sub.add_parser("diff", help="supersedes 句级 diff")
    p.add_argument("name")
    p.add_argument("vA")
    p.add_argument("vB")
    p = sub.add_parser("expose", help="登记一批料已送某厂商（用即退役台账，侧表 append-only）")
    p.add_argument("--name", required=True)
    p.add_argument("--vendor", required=True)
    p.add_argument("--version")
    p.add_argument("--batch", default="", help="送检批次（roundN / 任务包 id）")
    p.add_argument("--note", default="")
    p = sub.add_parser("exposed", help="列出某 bench 版本的送检台账")
    p.add_argument("--name", required=True)
    p.add_argument("--version")
    sub.add_parser("selftest", help="合成自检（临时 registry，不碰真库）")
    p = sub.add_parser("seal", help="发版封存")
    p.add_argument("--name", required=True)
    p.add_argument("--gold", required=True, help="datasets/ 下 gold 文件名")
    p.add_argument("--lang", default="zh")
    p.add_argument("--beta", type=float, default=1.0)
    p.add_argument("--version")
    p.add_argument("--supersedes", default="auto")
    p.add_argument("--source", default="")
    p.add_argument("--builder", default="")
    p.add_argument("--arms-banned", default="", help="逗号分隔臂名")
    p.add_argument("--provider-contamination", default="")
    p.add_argument("--notes", default="")
    args = ap.parse_args()
    return {"list": cmd_list, "current": cmd_current, "backfill": cmd_backfill,
            "verify": cmd_verify, "diff": cmd_diff, "seal": cmd_seal,
            "expose": cmd_expose, "exposed": cmd_exposed, "selftest": cmd_selftest}[args.cmd](args)


if __name__ == "__main__":
    raise SystemExit(main())
