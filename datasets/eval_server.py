#!/usr/bin/env python3
"""测评中心服务（进化中心 P0）：按需基准评测 + 层级归因 + 消融 + A/B 报告。

闭环定位：检测 → 反思 → 训练 → **测试**。本服务是「测试」环节的统一入口：
把原本散落在 CLI（`score_f05.py` / `eval_llm_mucgec.py` / `cargo test --test
mucgec_eval`）的评测能力收进一个 FastAPI 服务，供 api-server 代理（`POST
/gec/eval/run` 等）与 web-ui「进化中心 → 测评」面板调用。

核心能力：

1. **层级归因**（capability 模式）：对 gold 每条源句走 api-server 生产检测路径
   （`POST /gec/detect` + `force_llm`），每个预测错误带 `source`
   （rule / knowledge / decision / feature / statistical / llm）。每个 gold 编辑
   按「级联序首个重叠层」归因 → 各层召回份额；各层 P/R/F0.5（严格 (op, ref, span)
   匹配，`score_f05.py` 同口径）+ span 重叠口径 + 误报 + 句级门控。
2. **消融**（ablation）：经 `PUT /gec/settings` 临时关闭某层（decision / l3 / knowledge）→
   重跑 → 恢复设置；ΔF0.5 / ΔFP = 该层的**边际贡献**（级联效应也测得到）。
3. **换臂 A/B**：`llm_model_id` 切到注册表条目（cec3 / cec4 / generic / custom），
   跑同一基准 → 报告并排对比（UI diff 视图）。arm 还可以是
   `provider:<identity>[@<实例短名>]`（第三批：外部端点即臂）——批次级冒烟锁
   （smoke_then_full / smoke_only / full，发起即锁、同批不改）、新端点首跑强制冒烟、
   E3 跳闸 = run 继续 + 缺口标注、原始输出逐句封存进句子缓存（报告 cache_file）。
4. **漏斗**（funnel 模式）：level 2 自然级联（L3 门控、LLM 只跑长尾；
   不强制 LLM）→ LLM 触达率 + 级联前缀累计解决率（每层「先解决多少算多少」）。
5. **报告**：JSON + markdown 存 `datasets/eval_reports/`（gitignore），
   逐句结果缓存（`cache/`，中断可续跑；`fresh=true` 清空）。

用法：
  # 启动（api-server 需已运行；默认 127.0.0.1:4801，GEC_API 可覆盖）
  EVAL_PORT=4807 python3 eval_server.py

  # 冒烟（200 句子集）
  curl -s localhost:4807/eval/run -d '{"benchmark":"mucgec","arm":"cec3","subset":200}'
  # 轮询
  curl -s localhost:4807/eval/job/<id>

  # 自检（合成数据，无网络）
  python3 eval_server.py --selftest
"""
import argparse
import concurrent.futures
import hashlib
import json
import os
import random
import re
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

import gold_registry as G  # 同目录封存物库：manifest/digest/句id（docs/EVAL_PROVIDERS.md §3）
import offline_arm as OA  # 离线臂（文件臂）：任务包导出/交付物解析（docs/EVAL_PROVIDERS.md §9）

HERE = Path(__file__).resolve().parent
# api-server 鉴权凭证（网关锁定后 detect/settings 需要登录态）：传超管密钥的 Bearer。
# 用法：GEC_API_KEY="$LANGFIXER_ADMIN_TOKEN" EVAL_PORT=4807 python3 eval_server.py
API_KEY = os.environ.get("GEC_API_KEY") or None
REPORTS_DIR = HERE / "eval_reports"
CACHE_DIR = REPORTS_DIR / "cache"
# 批次级冒烟锁：batch_id → 首次发起时锁定的 smoke_policy（docs/EVAL_PROVIDERS.md §7）
BATCH_FILE = HERE / ".eval_smoke_batches.json"
# 端点指纹 → 已冒烟通过的 run 标记：provider 新端点首跑强制冒烟（§1 首跑禁缓存同类门）
SMOKE_FILE = HERE / ".eval_smoke_passed.json"
# 离线臂（文件臂）：任务包 run 目录 + 台账（docs/EVAL_PROVIDERS.md §9）
OFFLINE_DIR = REPORTS_DIR / "offline"
OFFLINE_FILE = HERE / ".eval_offline_runs.json"
# 文件臂 mode 无语义（不跑级联），导出/运行统一按此归一（mode 是缓存键成员）
OFFLINE_MODE = "capability"
# 冒烟档句数（smoke_then_full / smoke_only 未显式给 subset 时的抽样量）
SMOKE_N = 24

# 级联序（与 gec-core CascadeDetector 一致：① 规则 → ② 决策 → ②.5 知识 → ③-F L3 → ③ LLM）；
# 归因按此序取「首个重叠层」——漏斗中该句该编辑最先由谁解决
CASCADE_ORDER = ["rule", "decision", "knowledge", "feature", "statistical", "llm"]

BENCHMARKS = {
    "mucgec": {"file": "mucgec_gold.json", "lang": "zh", "splits": ["dev"], "beta": 0.5},
    "cscd": {"file": "cscd_gold.json", "lang": "zh", "splits": ["cscd", "sig15", "med", "law"], "beta": 1.0},
    "nacgec": {"file": "nacgec_gold.json", "lang": "zh", "splits": ["nacgec"], "beta": 0.5},
    # CTCDataset 原生（母语者）集：datasets/prepare_ctc.py；拼写集 β=1（Correction F1），
    # 语法/校对集 β=0.5（ChERRANT 口径）。全部源句已入去污染块表（prepare_l3_pool）
    "cscdns": {"file": "cscdns_gold.json", "lang": "zh", "splits": ["cscdns"], "beta": 1.0},
    "nlpcc23": {"file": "nlpcc23_gold.json", "lang": "zh", "splits": ["nlpcc23"], "beta": 1.0},
    "sig13": {"file": "sig13_gold.json", "lang": "zh", "splits": ["sig13"], "beta": 1.0},
    "sig14": {"file": "sig14_gold.json", "lang": "zh", "splits": ["sig14"], "beta": 1.0},
    "cctc": {"file": "cctc_gold.json", "lang": "zh", "splits": ["cctc"], "beta": 0.5},
    "midu": {"file": "midu_gold.json", "lang": "zh", "splits": ["midu"], "beta": 0.5},
    "miduf": {"file": "miduf_gold.json", "lang": "zh", "splits": ["miduf"], "beta": 0.5},
    "ctc21": {"file": "ctc21_gold.json", "lang": "zh", "splits": ["ctc21"], "beta": 0.5},
    "jfleg": {"file": "jfleg_gold.json", "lang": "en", "splits": ["dev", "test"], "beta": 0.5},
    # CEC-Blind 盲测：零曝光自建语料（cec-corpus 三道闸 + 专家复核；审校大赛题源）
    "cecblind": {"file": "cecblind_gold.json", "lang": "zh", "splits": ["eval"], "beta": 0.5},
}


def now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def short_id(*parts) -> str:
    h = hashlib.sha1("|".join(parts).encode("utf-8")).hexdigest()
    return h[:10]


def _git_commit() -> str:
    try:
        r = subprocess.run(["git", "-C", str(HERE.parent), "rev-parse", "--short", "HEAD"],
                           capture_output=True, text=True, timeout=5)
        return r.stdout.strip() or "unknown"
    except Exception:  # noqa: BLE001
        return "unknown"


def scorer_fingerprint() -> dict:
    """量具指纹（lm-eval 教训：配置 + 代码 commit 才是复现单位）。

    打分器文件集（eval_server + score_f05）内容 digest + 仓库 commit；报告必带，
    事后能区分「量具变了」与「被测对象变了」。打分口径本身不变（坐标系纪律）。"""
    h = hashlib.sha256()
    for name in ("eval_server.py", "score_f05.py"):
        p = HERE / name
        h.update(name.encode() + b"\0")
        h.update(p.read_bytes() if p.exists() else b"<missing>")
    return {"digest": "sha256:" + h.hexdigest()[:16], "commit": _git_commit()}


# ─────────────────────────────────────────────────────────────────────────────
# api-server 交互（detect / settings）
# ─────────────────────────────────────────────────────────────────────────────

def _auth(headers: dict) -> dict:
    if API_KEY:
        headers["Authorization"] = f"Bearer {API_KEY}"
    return headers


def api_get(server: str, path: str, timeout: float = 30.0):
    req = urllib.request.Request(f"{server}{path}", headers=_auth({}))
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)


def api_put(server: str, path: str, body: dict, timeout: float = 30.0):
    req = urllib.request.Request(
        f"{server}{path}", data=json.dumps(body).encode("utf-8"),
        headers=_auth({"Content-Type": "application/json"}), method="PUT",
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)


def detect(server: str, lang: str, text: str, force_llm: bool,
           level: int = 1, timeout: float = 960.0, attempts: int = 2) -> dict:
    """POST /gec/detect；5xx / 连接错误退避重试，4xx 立即失败（同 eval_llm_mucgec）。

    `level` 恒显式下发（服务端缺省 1 = 纯规则：不传 level 时 funnel 模式会
    静默退化成「只测规则层」，LLM / L3 层结构性为 0，报告失真）。

    **超时必须大于服务端自己的挂钟预算**（评测实例 `LLM_RETRY_BUDGET_SECS=900`）：
    客户端在服务端仍在等网关时弃单重投，等于凭空给网关加一路并发——11-12 定版
    跑到后半程就是被这个 180s×3 的客户端档打崩的（超时→重投→排队更长→更多超时）。
    所以默认 960s 等待、只重试一次（那次是为隧道断连准备，不是为慢句准备）。"""
    body = json.dumps(
        {"lang": lang, "text": text, "force_llm": force_llm, "level": level}
    ).encode("utf-8")
    last_err = None
    for i in range(attempts):
        try:
            req = urllib.request.Request(
                f"{server.rstrip('/')}/gec/detect", data=body,
                headers=_auth({"Content-Type": "application/json"}),
            )
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return json.load(r)
        except (urllib.error.HTTPError, urllib.error.URLError, TimeoutError, OSError) as e:
            code = getattr(e, "code", None)
            if code is not None and 400 <= code < 500:
                raise
            last_err = e
            if i < attempts - 1:
                time.sleep(2 * (i + 1))
    raise last_err


def get_settings(server: str) -> dict:
    return api_get(server, "/gec/settings")


def put_settings(server: str, **fields) -> dict:
    return api_put(server, "/gec/settings", fields)


# ─────────────────────────────────────────────────────────────────────────────
# provider 臂（第三批）：臂 = provider:<identity>[@<实例>]，docs/EVAL_PROVIDERS.md §2
# ─────────────────────────────────────────────────────────────────────────────

class ProviderBlocked(RuntimeError):
    """离线模式/端点未上线等配置性拦截 → 本次 run 直接终止（不是逐句缺口）。"""


class ProviderGap(RuntimeError):
    """E3 跳闸/服务故障（熔断打开、不可达…）→ 该句记缺口，run 继续 + 报告标注。"""


def parse_provider_arm(arm):
    """`provider:<identity>[@<实例>]` → (identity, 实例|None)；非 provider 臂返回 None。"""
    if not arm or not arm.startswith("provider:"):
        return None
    body = arm[len("provider:"):]
    if not body:
        return None
    identity, _, inst = body.partition("@")
    return identity or None, inst or None


def arm_slug(arm: str) -> str:
    # report_id 里嵌臂名：':' '@' 会被 _report_path 白名单剔掉，破坏写/读往返
    return arm.replace(":", "-").replace("@", "-")


def arm_banned_forms(arm: str, resolved: dict | None) -> list:
    """E2 双形态匹配：裸臂串与解析后的身份短形/实例全名都算禁用。"""
    forms = [arm]
    if resolved:
        forms += [f"provider:{resolved['identity']}", resolved["arm_name"]]
    return list(dict.fromkeys(forms))


def parse_file_arm(arm):
    """`file:<vendor>` → vendor；非文件臂返回 None（docs/EVAL_PROVIDERS.md §9）。"""
    if not arm or not arm.startswith("file:"):
        return None
    return arm[len("file:"):] or None


def resolve_offline_run(benchmark: str, split, digest: str, vendor: str) -> dict | None:
    """按 数据集@digest + 厂商 取最新已回收任务包；无则 None（发起前先 export+ingest）。"""
    picked = None
    for rid, run in _load_json_map(OFFLINE_FILE).items():
        if (run.get("benchmark"), run.get("split"), run.get("digest")) != (benchmark, split, digest):
            continue
        v = (run.get("vendors") or {}).get(vendor)
        if v and (picked is None or v["ingested_at"] > picked[1]["ingested_at"]):
            picked = (rid, v)
    if picked is None:
        return None
    rid, v = picked
    return {"orun_id": rid, "vendor": vendor, "cache_file": v["cache_file"],
            "endpoint_fp": v["endpoint_fp"],
            "summary": {k: v.get(k) for k in ("n_proposals", "downgraded",
                                              "unattributed", "format_revisions",
                                              "artifact_sha256", "parser_version")}}


def resolve_provider_arm(server: str, arm: str) -> dict:
    """provider 臂 → 端点（存在 + 已上线 + 过 E6 门）；错误抛 ValueError（文案直出 400）。"""
    parsed = parse_provider_arm(arm)
    if parsed is None or not parsed[0]:
        raise ValueError(f"provider 臂缺少身份：provider:<identity>[@<实例短名>]（{arm}）")
    identity, inst = parsed
    try:
        reg = api_get(server, "/gec/providers")
    except Exception as e:  # noqa: BLE001
        raise ValueError(f"provider 臂读不到端点注册表（api-server 在跑？）：{e}") from e
    eps = [ep for ep in reg.get("endpoints", []) if ep.get("identity") == identity]
    if inst:
        eps = [ep for ep in eps if ep.get("id") == inst]
    if not eps:
        raise ValueError(f"provider 臂解析不到端点：{arm}（端点管理未登记）")
    online = [ep for ep in eps if ep.get("enabled") and ep.get("gate_passed")]
    if not online:
        raise ValueError(f"端点 {arm} 未上线（需过 E6 探测门且处于上线态）；发起页应置灰置")
    if len(online) > 1 and not inst:
        raise ValueError(f"身份 {identity} 有多个在线实例，请用 provider:{identity}@<实例短名>")
    ep = online[0]
    return {"identity": identity, "endpoint_id": ep["id"],
            "fingerprint": ep.get("fingerprint") or "", "arm_name": ep.get("arm_name") or arm}


def provider_call(server: str, endpoint_id: str, text: str, timeout: float = 180.0) -> dict:
    """POST /gec/providers/call；403/404/409 → ProviderBlocked，5xx → ProviderGap（E3）。"""
    body = json.dumps({"endpoint_id": endpoint_id, "text": text}).encode("utf-8")
    req = urllib.request.Request(
        f"{server.rstrip('/')}/gec/providers/call", data=body,
        headers=_auth({"Content-Type": "application/json"}),
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        try:
            detail = e.read().decode("utf-8", "replace")[:300]
        except Exception:  # noqa: BLE001
            detail = ""
        if e.code == 403:
            raise ProviderBlocked(f"离线模式拦截 provider 臂：{detail}") from e
        if e.code in (404, 409):
            raise ProviderBlocked(f"provider 臂端点不可用：{detail}") from e
        raise ProviderGap(f"HTTP {e.code}: {detail}") from e


def _load_json_map(path: Path) -> dict:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}


def _load_keys(path: Path) -> dict:
    """keys 侧文件 → sid → 行（缺行/坏行跳过）。"""
    rows = {}
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except OSError:
        return rows
    for line in lines:
        try:
            row = json.loads(line)
            rows[row["sid"]] = row
        except (json.JSONDecodeError, KeyError):
            continue
    return rows


def _dump_json_map(path: Path, data: dict):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=1), encoding="utf-8")


def batch_policy_lock(path: Path, batch_id: str, policy: str) -> str | None:
    """批次级冒烟锁：首次发起的策略落盘；同 batch 改策略 → 返回错误文案（发起即锁，
    改策略 = 另开新批次，docs/EVAL_PROVIDERS.md §7）。None = 通过。"""
    reg = _load_json_map(path)
    seen = reg.get(batch_id)
    if seen is None:
        reg[batch_id] = policy
        _dump_json_map(path, reg)
        return None
    if seen != policy:
        return (f"本批已锁定冒烟策略「{seen}」（同批不改；要改策略请另开新批次），"
                f"本次请求「{policy}」")
    return None


def smoke_passed_get(path: Path, fingerprint: str) -> bool:
    return bool(fingerprint) and bool(_load_json_map(path).get(fingerprint))


def smoke_passed_mark(path: Path, fingerprint: str, run_ref: str):
    if not fingerprint:
        return
    reg = _load_json_map(path)
    reg.setdefault(fingerprint, []).append(run_ref)
    _dump_json_map(path, reg)


def smoke_phase_items(items, subset, seed, benchmark, split, key="smoke") -> list:
    """冒烟抽样：min(subset 或 SMOKE_N, 全量) 句，确定性抽样（可复现）。"""
    n = min(subset or SMOKE_N, len(items))
    rng = random.Random(f"{seed}:{benchmark}:{split}:{key}")
    return rng.sample(items, n)


def _kset(row_keys, field):
    return {(k[0], k[1], tuple(k[2])) for k in row_keys.get(field, [])}


def _krow(ed_list, text) -> list:
    """编辑列表 → keys 侧文件的严格键行（与 score_sentences 同口径 norm_span）。"""
    out = []
    for e in ed_list:
        op, ref, span = edit_key(e, text)
        out.append([op, ref, list(span)])
    return out


def arm_delta(base_rows: dict, prov_rows: dict) -> dict | None:
    """provider 臂相对基线的严格键增量（keys 侧文件 sid → {gold,pred,gap?}）。

    增量召回 = 基线未命中而 provider 臂命中的 gold 编辑占比；增量 FP = provider 臂
    严格 FP 键不在基线 FP 集的句级计数；一致率 = 同句 pred 严格键集相等占比
    （基线对照；与「双臂一致率 = 同句跑两遍」口径不同）。任一侧缺口句不计入。"""
    common = [sid for sid, row in prov_rows.items()
              if sid in base_rows and not row.get("gap") and not base_rows[sid].get("gap")]
    if not common:
        return None
    total_gold = new_hits = inc_fp = consistent = 0
    for sid in common:
        gold, base_p, prov_p = (_kset(base_rows[sid], "gold"), _kset(base_rows[sid], "pred"),
                                _kset(prov_rows[sid], "pred"))
        total_gold += len(gold)
        new_hits += len(gold & prov_p - base_p)
        inc_fp += len((prov_p - gold) - (base_p - gold))
        consistent += int(prov_p == base_p)
    return {"incremental_recall": round(new_hits / total_gold, 4) if total_gold else 0.0,
            "incremental_recall_n": new_hits,
            "incremental_fp": inc_fp,
            "consistency": round(consistent / len(common), 4)}


# ─────────────────────────────────────────────────────────────────────────────
# 计分（与 score_f05.py / mucgec_eval.rs 同口径）
# ─────────────────────────────────────────────────────────────────────────────

def norm_span(text: str, span) -> list:
    """把 span 归一到「空白不敏感」坐标：S/D 右端点剥尾随空白（JFLEG gold 的
    含空白约定，`make_gold.py` 明文）；零宽插入点若落在空白后（gold 取下词起点）
    向左归一到词尾。中文 gold 无空白 → 恒等变换。越界端点不动（防御畸形 gold）。"""
    a, b = span
    while b > a and 0 <= b - 1 < len(text) and text[b - 1].isspace():
        b -= 1
    while a == b and a >= 1 and a - 1 < len(text) and text[a - 1].isspace():
        a -= 1
        b -= 1
    return [a, b]


def edit_key(e: dict, text: str | None = None):
    """严格匹配键 (op, ref, span)。

    传 `text` 时先经 norm_span 空白不敏感化：JFLEG gold 的 S/D span 含尾随空白、
    插入锚点取下词起点，而生产侧 LLM 句级 diff 产出的预测 span 是词界精确的——
    两套坐标系直接比，英文 strict 命中恒为 0（11-12 定版 jfleg 4466 预测 0 命中
    的根因：量具口径错位，不是检测能力）。不传 `text` 保持原行为。"""
    span = norm_span(text, e["span"]) if text is not None else e["span"]
    return (e["op"], e.get("ref", ""), tuple(span))


def fb_score(tp, n_pred, n_gold, beta):
    b2 = beta * beta
    p = tp / n_pred if n_pred else 0.0
    r = tp / n_gold if n_gold else 0.0
    f = (1 + b2) * p * r / (b2 * p + r) if (b2 * p + r) else 0.0
    return p, r, f


def spans_overlap(a, b):
    # 零宽（插入）span：仅同插入点视为重叠；否则用严格不等式区间（相邻不算重叠）
    if a[0] == a[1] and b[0] == b[1]:
        return a[0] == b[0]
    return a[0] < b[1] and b[0] < a[1]


def to_pred_edits(errs):
    """api-server 错误项 → gold 同构编辑（保留 source 供层级归因）。"""
    out = []
    for e in errs:
        span = e.get("span") or [0, 0]
        orig = e.get("original") or ""
        corr = e.get("correction") or ""
        if not orig and not corr:
            continue
        if orig and corr and orig != corr:
            op = "S"
        elif not orig:
            op = "I"
        else:
            op = "D"
        out.append({
            "op": op, "src": orig, "ref": corr, "span": span,
            "source": e.get("source") or "rule",
        })
    return out


def gate_stats(tp, fp, fn, tn):
    prec = tp / (tp + fp) if tp + fp else 0.0
    rec = tp / (tp + fn) if tp + fn else 0.0
    f1 = 2 * prec * rec / (prec + rec) if prec + rec else 0.0
    return {"tp": tp, "fp": fp, "fn": fn, "tn": tn,
             "precision": round(prec, 4), "recall": round(rec, 4), "f1": round(f1, 4)}


# 漏斗前缀（级联序的累积）：每层「先解决多少算多少」
FUNNEL_PREFIXES = [
    ("① 规则", ["rule"]),
    ("①+② 决策", ["rule", "decision"]),
    ("①+②+②.5 知识", ["rule", "decision", "knowledge"]),
    ("①+②+②.5+③-F L3", ["rule", "decision", "knowledge", "feature"]),
    ("全级联", list(CASCADE_ORDER)),
]


def score_sentences(sentences, beta=0.5):
    """sentences: [{src, gold: [edit], preds: [edit+source], llm_ran: bool, llm_ms: int}]

    产出 overall / 各层（CASCADE_ORDER）的：
    - 严格口径（(op, ref, span) 全同，score_f05 口径）：TP / P / R / Fβ
    - 重叠口径（span 相交，mucgec_eval 口径）：TP / R / FP
    - 召回份额：每个 gold 编辑按级联序归因到首个重叠层
    - 句级门控：该层对该句是否产出过错误
    - 漏斗（funnel 模式）：LLM 触达率 + 级联前缀累计解决率
    """
    n_gold = sum(len(s["gold"]) for s in sentences)
    n_gold_sents = sum(1 for s in sentences if s["gold"])

    for s in sentences:
        # 严格键与重叠判定走同一套空白不敏感坐标（norm_span），中文恒等、英文
        # 消除 gold 含空白约定与预测词界精确的坐标系错位（见 norm_span docstring）
        s["gold_keys"] = {edit_key(e, s["src"]) for e in s["gold"]}
        s["gold_spans"] = [norm_span(s["src"], e["span"]) for e in s["gold"]]
        s["pred_spans"] = [norm_span(s["src"], p["span"]) for p in s["preds"]]

    layers = {
        name: {
            "n_pred": 0, "tp_strict": 0, "fp_strict": 0,
            "tp_overlap": 0, "fp_overlap": 0,
            "gate": [0, 0, 0, 0],  # tp, fp, fn, tn（该层对该句有无产出）
            "attributed_gold": 0,  # 召回份额（重叠归因）
        }
        for name in CASCADE_ORDER
    }
    overall = {
        "n_pred": 0, "tp_strict": 0, "fp_strict": 0,
        "tp_overlap": 0, "fp_overlap": 0,
        "gate": [0, 0, 0, 0],
    }

    for s in sentences:
        g_has = bool(s["gold"])
        any_pred = False
        s_edit_hit = [False] * len(s["gold"])  # 每个 gold 编辑是否被任一层重叠命中
        for pi, p in enumerate(s["preds"]):
            overall["n_pred"] += 1
            any_pred = True
            lay = layers.get(p["source"])
            if lay is not None:
                lay["n_pred"] += 1
            hit_gi = None
            for gi, gs in enumerate(s["gold_spans"]):
                if spans_overlap(s["pred_spans"][pi], gs):
                    hit_gi = gi
                    break
            if hit_gi is None:
                overall["fp_overlap"] += 1
                if lay is not None:
                    lay["fp_overlap"] += 1
                continue
            overall["tp_overlap"] += 1
            if lay is not None:
                lay["tp_overlap"] += 1
            s_edit_hit[hit_gi] = True
            if edit_key(p) in s["gold_keys"]:
                overall["tp_strict"] += 1
                if lay is not None:
                    lay["tp_strict"] += 1
            else:
                overall["fp_strict"] += 1
                if lay is not None:
                    lay["fp_strict"] += 1
        # 句级门控（overall + 各层）
        for name in CASCADE_ORDER:
            lay = layers[name]
            lay_has = any(p["source"] == name for p in s["preds"])
            if g_has and lay_has:
                lay["gate"][0] += 1
            elif lay_has:
                lay["gate"][1] += 1
            elif g_has:
                lay["gate"][2] += 1
            else:
                lay["gate"][3] += 1
        if g_has and any_pred:
            overall["gate"][0] += 1
        elif any_pred:
            overall["gate"][1] += 1
        elif g_has:
            overall["gate"][2] += 1
        else:
            overall["gate"][3] += 1
        # 召回份额：每个 gold 编辑归因到级联序首个重叠层
        for gi, gs in enumerate(s["gold_spans"]):
            for name in CASCADE_ORDER:
                if any(spans_overlap(ps, gs) and p["source"] == name
                       for p, ps in zip(s["preds"], s["pred_spans"])):
                    layers[name]["attributed_gold"] += 1
                    break
        # 漏斗：LLM 触达 + 级联前缀累计解决（按 gold 编辑计数）
        if s.get("llm_ran"):
            s["_llm_ms"] = s.get("llm_ms") or 0
        fh = s.setdefault("_funnel_hit", [0] * len(FUNNEL_PREFIXES))
        for pi, (_, names) in enumerate(FUNNEL_PREFIXES):
            for gi in range(len(s["gold"])):
                if s_edit_hit[gi] and any(
                    spans_overlap(ps, s["gold_spans"][gi]) and p["source"] in names
                    for p, ps in zip(s["preds"], s["pred_spans"])
                ):
                    fh[pi] += 1

    # 漏斗汇总
    n_sents = len(sentences)
    llm_ran = sum(1 for s in sentences if s.get("llm_ran"))
    llm_ms = [s["_llm_ms"] for s in sentences if s.get("llm_ran") and "_llm_ms" in s]
    funnel = {
        # 成本一等指标：LLM 调用量（绝对数 + 每百句归一化）
        "llm_calls": llm_ran,
        "llm_calls_per_100": round(llm_ran * 100 / n_sents, 1) if n_sents else 0.0,
        "llm_reach": round(llm_ran / n_sents, 4) if n_sents else 0.0,
        "avg_llm_ms": round(sum(llm_ms) / len(llm_ms)) if llm_ms else 0,
        "cumulative": [
            {
                "prefix": label,
                "resolved": sum(s.get("_funnel_hit", [0] * len(FUNNEL_PREFIXES))[pi] for s in sentences),
                "rate": 0.0,
            }
            for pi, (label, _) in enumerate(FUNNEL_PREFIXES)
        ],
    }
    if n_gold:
        for c in funnel["cumulative"]:
            c["rate"] = round(c["resolved"] / n_gold, 4)

    def pack(d, is_overall=False):
        p_strict = d["tp_strict"] / d["n_pred"] if d["n_pred"] else 0.0
        r_strict = d["tp_strict"] / n_gold if n_gold else 0.0
        b2 = beta * beta
        f = (1 + b2) * p_strict * r_strict / (b2 * p_strict + r_strict) if (b2 * p_strict + r_strict) else 0.0
        out = {
            "n_pred": d["n_pred"], "tp_strict": d["tp_strict"],
            "p_strict": round(p_strict, 4), "r_strict": round(r_strict, 4),
            "f_beta": round(f, 4),
            "tp_overlap": d["tp_overlap"],
            "r_overlap": round(d["tp_overlap"] / n_gold, 4) if n_gold else 0.0,
            "fp_strict": d["fp_strict"],
            "fp_overlap": d["fp_overlap"],
            "gate": gate_stats(*d["gate"]),
        }
        if not is_overall:
            out["recall_share"] = round(d["attributed_gold"] / n_gold, 4) if n_gold else 0.0
            out["attributed_gold"] = d["attributed_gold"]
        return out

    return {
        "n_sentences": n_sents,
        "n_gold_sentences": n_gold_sents,
        "n_gold_edits": n_gold,
        "overall": pack(overall, is_overall=True),
        "layers": {n: pack(layers[n]) for n in CASCADE_ORDER},
        "funnel": funnel,
    }


# ─────────────────────────────────────────────────────────────────────────────
# run 编排：设置快照 → 换臂/消融 → 逐句检测（缓存 + 并发）→ 恢复 → 报告
# ─────────────────────────────────────────────────────────────────────────────

def load_gold(benchmark: str, split: str | None, version: str | None = None):
    """gold 读取唯一入口：先经 registry manifest 解析当前/指定版本并做 digest
    断言（E1：gold 被替换而未发版 → 拒跑，堵 sig15 型事故），再按 split 过滤。"""
    spec = BENCHMARKS[benchmark]
    manifest = G.resolve(benchmark, version)
    problems = G.verify_digest(manifest)
    if problems:
        raise G.RegistryError("；".join(problems))
    items = G.load_items(G.gold_path_of(manifest))
    if split:
        items = [it for it in items if it.get("split") == split]
    return items, spec, manifest


def abl_fp(ablation) -> str:
    if not ablation:
        return "none"
    parts = []
    if ablation.get("decision") is False:
        parts.append("dec-off")
    if ablation.get("l3") is False:
        parts.append("l3-off")
    if ablation.get("knowledge") is False:
        parts.append("know-off")
    return "+".join(parts) or "none"


def cache_path(benchmark: str, split: str | None, arm: str, ablation, mode: str,
               subset: int | None = None, digest8: str | None = None,
               endpoint_fp: str | None = None) -> Path:
    # subset 是抽样冒烟档：若与全量共用缓存路径，--fresh 会把正式定版缓存整份清掉
    # digest8 = gold manifest 短哈希：旧缓存不含 gold 内容，gold 被换后旧缓存照
    # 命中是 sig15 事故根因；端点指纹为 provider 臂预留（新端点首跑禁缓存的同类门）
    name = (f"{benchmark}" + (f"_{split}" if split else "") + f"_{arm}_{abl_fp(ablation)}_{mode}"
            + (f"_subset{subset}" if subset else "")
            + (f"_{digest8}" if digest8 else "")
            + (f"_{endpoint_fp}" if endpoint_fp else ""))
    return CACHE_DIR / f"{name}.jsonl"


def load_cache(path: Path) -> dict:
    out = {}
    if path.exists():
        for line in path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            try:
                rec = json.loads(line)
                out[rec["text"]] = rec
            except (json.JSONDecodeError, KeyError):
                continue
    return out




def append_cache(path: Path, rec: dict):
    with open(path, "a", encoding="utf-8") as f:
        f.write(json.dumps(rec, ensure_ascii=False) + "\n")


def run_eval_job(job: dict, server: str, cfg: dict):
    """执行一次评测（同步；由 FastAPI 线程池调用）。"""
    benchmark = cfg["benchmark"]
    split = cfg.get("split")
    arm = cfg.get("arm") or "current"
    mode = cfg.get("mode") or "capability"  # capability = force_llm；funnel = level 2 自然级联；rules = level 1 纯规则
    ablation = cfg.get("ablation")  # {"decision": false, "l3": false, "knowledge": false} | None
    subset = cfg.get("subset")
    seed = cfg.get("seed", 42)
    workers = max(1, min(16, int(cfg.get("workers", 8))))
    fresh = bool(cfg.get("fresh"))
    version = cfg.get("version")  # None = registry 当前版
    provider = cfg.get("provider")  # 路由已解析的 provider 端点；None = 非 provider 臂
    offline = cfg.get("offline")  # 文件臂已回收任务包（export+ingest 完成）；None = 非离线臂
    policy = cfg.get("smoke_policy") or "smoke_then_full"
    batch_id = cfg.get("batch_id")

    def fail(msg: str):
        job["status"] = "error"
        job["error"] = msg
        job["done_at"] = now_iso()

    scorer = scorer_fingerprint()
    try:
        items, spec, manifest = load_gold(benchmark, split, version)
        lang = spec["lang"]
        beta = spec["beta"]
        if subset:
            rng = random.Random(f"{seed}:{benchmark}:{split}")
            items = rng.sample(items, min(subset, len(items)))
        if not items:
            return fail(f"gold 为空（benchmark={benchmark} split={split}）")

        # 1) 设置快照（文件臂不碰服务端设置，也不碰 api-server）
        if offline:
            job["config"] = {"arm": arm, "offline": {
                k: offline[k] for k in ("orun_id", "vendor", "endpoint_fp")}}
        else:
            settings = get_settings(server)
            snapshot = {
                "llm_model_id": settings.get("llm_model_id", ""),
                "decision_enabled": settings.get("decision", {}).get("enabled"),
                "l3_enabled": settings.get("l3", {}).get("enabled"),
                "knowledge_enabled": settings.get("knowledge_enabled", True),
            }
            # 2) 应用目标配置（换臂 + 消融；provider 臂断不可当 llm_model_id 下发）
            put_body = {}
            if arm != "current" and not provider:
                put_body["llm_model_id"] = arm
            if ablation:
                if ablation.get("decision") is False:
                    put_body["decision"] = {"enabled": False}
                if ablation.get("l3") is False:
                    put_body["l3"] = {"enabled": False}
                if ablation.get("knowledge") is False:
                    put_body["knowledge_enabled"] = False
            if put_body:
                put_settings(server, **put_body)
            eff = get_settings(server)
            job["config"] = {
                "llm_model_id": eff.get("llm_model_id"),
                "llm_model": eff.get("llm", {}).get("model"),
                "llm_enabled": eff.get("llm", {}).get("enabled"),
                "decision_enabled": eff.get("decision", {}).get("enabled"),
                "l3_enabled": eff.get("l3", {}).get("enabled"),
                "knowledge_enabled": eff.get("knowledge_enabled", True),
                "embedding_configured": bool(eff.get("embedding", {}).get("endpoint")),
                "arm": arm,  # referenced_reports（删除引用检查）靠它认臂
            }
            if provider:
                job["config"]["provider"] = dict(provider)
    except G.RegistryError as e:
        return fail(str(e))
    except Exception as e:  # noqa: BLE001
        return fail(f"设置应用失败: {e}")

    job["config"]["dataset"] = {"name": benchmark, "version": manifest["version"],
                                 "digest": manifest["digest"]}
    job["config"]["scorer"] = scorer

    endpoint_fp = (provider or {}).get("fingerprint") or (offline or {}).get("endpoint_fp") or None
    cpath = cache_path(benchmark, split, arm_slug(arm), ablation, mode, subset,
                       digest8=G.digest8(manifest["digest"]), endpoint_fp=endpoint_fp)
    offline_cache = load_cache(Path(offline["cache_file"])) if offline else {}
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    if fresh:
        if cpath.exists():
            cpath.unlink()
    force = mode == "capability"
    # funnel = 自然级联（level 2：L3 门控，LLM 只跑长尾）；
    # capability = force_llm（level 1 + 强制 LLM，测各层能力）
    level = 2 if mode == "funnel" else 1

    def one(text: str, cache: dict, path: Path) -> dict:
        if offline:
            # 文件臂：不碰网络，只读回收时落盘的封存缓存；缺样本 = 缺口，run 继续
            rec = offline_cache.get(text)
            if rec is None:
                raise ProviderGap("离线臂未回收该句（交付物缺该样本或对齐失败）")
            return rec
        rec = cache.get(text)
        if rec is not None:
            return rec
        if provider:
            # provider 臂：走 /gec/providers/call，不经 /gec/detect；原始 issues
            # 逐句封存进句子缓存（打分是报告期可复算视图，不回刷 provider）
            resp = provider_call(server, provider["endpoint_id"], text)
            rec = {
                "text": text,
                "errors": resp.get("errors") or [],
                "preds": to_pred_edits(resp.get("errors") or []),
                "llm_ran": False,
                "llm_ms": 0,
                "raw": resp.get("issues") or [],
                "latency_ms": resp.get("latency_ms"),
                "ts": now_iso(),
            }
            append_cache(path, rec)
            cache[text] = rec
            return rec
        resp = detect(server, lang, text, force_llm=force, level=level)
        timings = resp.get("timings") or {}
        llm_ms = 0
        for k in ("llm_ms", "llm"):
            if isinstance(timings.get(k), (int, float)):
                llm_ms = int(timings[k])
                break
        preds = to_pred_edits(resp.get("errors") or [])
        rec = {
            "text": text,
            "errors": resp.get("errors") or [],
            "preds": preds,
            "llm_ran": llm_ms > 0 or any(p["source"] == "llm" for p in preds),
            "llm_ms": llm_ms,
            "decision_abstained": resp.get("decision_abstained", False),
            "ts": now_iso(),
        }
        append_cache(path, rec)
        cache[text] = rec
        return rec

    def run_pass(pass_items, path: Path, phase: str) -> tuple:
        """一个阶段的逐句检测（缓存读写 + 进度 + E3 缺口计数）。"""
        cache = load_cache(path)
        job["status"] = "running"
        job["progress"] = {"done": 0, "total": len(pass_items), "phase": phase}
        results, failed, gaps = [], 0, []
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
            futs = {pool.submit(one, it["src"], cache, path): it for it in pass_items}
            for fut in concurrent.futures.as_completed(futs):
                it = futs[fut]
                try:
                    results.append(fut.result())
                except ProviderGap as e:
                    gaps.append(it["src"])
                    results.append({
                        "text": it["src"], "preds": [], "llm_ran": False,
                        "llm_ms": 0, "errors": [], "gap": str(e),
                    })
                except ProviderBlocked:
                    raise
                except Exception as e:  # noqa: BLE001
                    failed += 1
                    import traceback
                    traceback.print_exc()
                    results.append({
                        "text": it["src"], "preds": [], "llm_ran": False,
                        "llm_ms": 0, "errors": [], "failed": True,
                        "error": f"{type(e).__name__}: {e}",
                    })
                job["progress"]["done"] += 1
        return results, failed, gaps

    # 3) 批次级冒烟门（发起即锁）：smoke_then_full 先抽样后全量；smoke_only 仅抽样；
    #    新 provider 端点（指纹无冒烟通过标记）即使 policy=full 也强制先冒烟
    #    （§1 新端点首跑禁缓存同类门；本次 run 自动升级，不算改批次策略）。
    results, failed, smoke_only = [], 0, False
    scored_items = items
    need_smoke = policy in ("smoke_then_full", "smoke_only") or bool(
        provider and not smoke_passed_get(SMOKE_FILE, provider["fingerprint"]))
    if provider and need_smoke and policy == "full":
        job.setdefault("warnings", []).append(
            "provider 新端点首跑：已自动改为先冒烟后全量（本次 run 内升级，不改批次锁定）")
    try:
        if need_smoke:
            s_items = smoke_phase_items(items, cfg.get("smoke_subset"), seed, benchmark, split)
            scpath = cache_path(benchmark, split, arm_slug(arm), ablation, mode,
                                len(s_items), digest8=G.digest8(manifest["digest"]),
                                endpoint_fp=endpoint_fp)
            if fresh and scpath.exists():
                scpath.unlink()
            s_res, s_failed, s_gaps = run_pass(s_items, scpath, "smoke")
            if s_failed:
                return fail(f"冒烟失败（{s_failed}/{len(s_items)} 句调用失败），全量未执行；"
                            f"检查端点/设置后重发起")
            if provider:
                smoke_passed_mark(SMOKE_FILE, provider["fingerprint"], job["id"])
            if policy == "smoke_only":
                scored_items, results, failed = s_items, s_res, s_failed
                smoke_only = True
            else:
                # 冒烟句结果迁入全量缓存：同批冒烟句不二次实调（付费端点成本纪律）；
                # 文件臂本就零实调（one 直读封存缓存），无需迁移
                if not offline:
                    have = set(load_cache(cpath))
                    with open(cpath, "a", encoding="utf-8") as f:
                        for rec in s_res:
                            if not rec.get("failed") and not rec.get("gap") \
                                    and rec.get("text") not in have:
                                f.write(json.dumps(rec, ensure_ascii=False) + "\n")
            results, failed, _ = run_pass(items, cpath, "full")
        else:
            results, failed, _ = run_pass(items, cpath, "full")
    except ProviderBlocked as e:
        return fail(f"provider 臂被拦截：{e}")
    finally:
        # 4) 恢复设置（无论成败；provider 臂未动过 llm_model_id，也无需恢复）
        try:
            restore = {}
            if offline:
                pass  # 文件臂未动任何设置
            elif arm != "current" and not provider:
                restore["llm_model_id"] = snapshot["llm_model_id"]
            if ablation and not offline:
                if ablation.get("decision") is False and snapshot["decision_enabled"]:
                    restore["decision"] = {"enabled": True}
                if ablation.get("l3") is False and snapshot["l3_enabled"]:
                    restore["l3"] = {"enabled": True}
                if ablation.get("knowledge") is False and snapshot["knowledge_enabled"]:
                    restore["knowledge_enabled"] = True
            if restore:
                put_settings(server, **restore)
        except Exception:  # noqa: BLE001
            job.setdefault("warnings", []).append("设置恢复失败，请手动检查 /gec/settings")

    # 5) 计分（按 gold 顺序对齐；smoke_only 只对抽样集计分）
    by_text = {r["text"]: r for r in results}
    sentences = []
    for it in scored_items:
        rec = by_text.get(it["src"])
        if rec is None:
            continue
        sentences.append({
            "src": it["src"],
            "gold": it.get("edits") or [],
            "preds": rec.get("preds") or [],
            "llm_ran": rec.get("llm_ran", False),
            "llm_ms": rec.get("llm_ms", 0),
        })
    scored = score_sentences(sentences, beta=beta)
    gap_ids = [G.sent_id(r["text"]) for r in results if r.get("gap")]
    lat = sorted(r["latency_ms"] for r in results if isinstance(r.get("latency_ms"), (int, float)))

    report_id = (
        f"{datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%SZ')}"
        f"_{benchmark}" + (f"_{split}" if split else "")
        + f"_{arm_slug(arm)}" + (f"_abl_{abl_fp(ablation)}" if ablation else "")
        + f"_{mode}" + ("_smoke" if smoke_only else "")
    )
    report = {
        "id": report_id,
        "ts": now_iso(),
        "benchmark": benchmark,
        "split": split,
        "lang": lang,
        "beta": beta,
        "arm": arm,
        "mode": mode,
        "ablation": ablation,
        "dataset": {"name": benchmark, "version": manifest["version"],
                     "digest": manifest["digest"],
                     "provider_contamination": manifest.get("provider_contamination"),
                     "n_gold_edits": scored["n_gold_edits"]},
        "scorer": scorer,
        "config": job.get("config"),
        "provider": dict(provider,
                         latency_ms_p50=lat[len(lat) // 2] if lat else None,
                         latency_ms_p95=lat[min(len(lat) - 1, int(len(lat) * 0.95))] if lat else None,
                         smoke_passed=bool(provider)) if provider else None,
        "offline": dict(offline["summary"], run_id=offline["orun_id"],
                        vendor=offline["vendor"]) if offline else None,
        "provider_gaps": {"count": len(gap_ids), "sentence_ids": gap_ids},
        "batch_id": batch_id,
        "smoke_policy": policy,
        "smoke_only": smoke_only,
        "cache_file": cpath.name,
        "sentences": {
            "total": len(scored_items),
            "ok": len(scored_items) - failed,
            "failed": failed,
        },
        **scored,
    }
    REPORTS_DIR.mkdir(parents=True, exist_ok=True)
    # 严格键侧文件：compare/C03 矩阵的增量召回/增量 FP/一致率底稿（句级严格键）
    kpath = REPORTS_DIR / f"{report_id}.keys.jsonl"
    with open(kpath, "w", encoding="utf-8") as f:
        for it in scored_items:
            rec = by_text.get(it["src"])
            if rec is None:
                continue
            row = {"sid": G.sent_id(it["src"])}
            if rec.get("gap"):
                row["gap"] = rec["gap"]
            row["gold"] = _krow(it.get("edits") or [], it["src"])
            row["pred"] = _krow(rec.get("preds") or [], it["src"])
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
    report["keys_file"] = kpath.name
    rpath = REPORTS_DIR / f"{report_id}.json"
    rpath.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    mpath = REPORTS_DIR / f"{report_id}.md"
    mpath.write_text(render_markdown(report), encoding="utf-8")
    report["report_md"] = mpath.name
    job["status"] = "done"
    job["report_id"] = report_id
    job["done_at"] = now_iso()
    return report


def render_markdown(r: dict) -> str:
    lines = [
        f"# 测评报告 {r['id']}",
        "",
        f"- 基准：{r['benchmark']}" + (f" / {r['split']}" if r.get("split") else "")
        + f"（{r['lang']}，β={r['beta']:g}）",
        f"- 模式：{r['mode']}"
        + (f"；消融：{json.dumps(r['ablation'], ensure_ascii=False)}" if r.get("ablation") else ""),
    ]
    ds = r.get("dataset") or {}
    if ds:
        lines.append(f"- 数据集：{ds.get('name')}@{ds.get('version')} "
                     f"digest={G.digest8(ds['digest'])}")
        if ds.get("provider_contamination") == "possible":
            lines.append("- ⚠ 数据集可能被 provider 污染：provider 臂横向结论必须带「污染不可排除」")
    pv = r.get("provider")
    if pv:
        lines.append(f"- provider 臂：{pv.get('arm_name')}（端点指纹 {pv.get('fingerprint') or '?'}；"
                     f"p50 {pv.get('latency_ms_p50')}ms / p95 {pv.get('latency_ms_p95')}ms；"
                     f"冒烟{'通过' if pv.get('smoke_passed') else '未通过'}）")
        if r.get("cache_file"):
            lines.append(f"- 原始输出封存：逐句缓存 {r['cache_file']}（打分器修正只重打分，不回刷）")
    ofl = r.get("offline")
    if ofl:
        lines.append(f"- 离线臂 file:{ofl['vendor']}：任务包 {ofl['run_id']}；解析器 "
                     f"{ofl['parser_version']}；提案 {ofl['n_proposals']}（降级段落级 "
                     f"{ofl['downgraded']}，未归属 {ofl['unattributed']}，格式修订 "
                     f"{ofl['format_revisions']}）；交付物 {ofl['artifact_sha256']}")
    pg = r.get("provider_gaps") or {}
    if pg.get("count"):
        ids = pg.get("sentence_ids") or []
        lines.append(f"- ⚠ E3 缺口：{pg['count']} 句 provider 调用失败，按无预测计分（是缺口，不是零分）："
                     + "、".join(ids[:10]) + ("…" if len(ids) > 10 else ""))
    if r.get("smoke_only"):
        lines.append("- 注：本报告仅冒烟抽样（smoke_only），用于连通/成本验证，不作 gate 结论")
    sc = r.get("scorer") or {}
    if sc:
        lines.append(f"- 量具：{sc.get('digest', '')} @ {sc.get('commit', '')}")
    cfg = r.get("config") or {}
    arm_line = f"- 臂：{r['arm']}"
    if cfg.get("llm_model"):
        arm_line += f"（{cfg['llm_model']}）"
    arm_line += f"；decision={cfg.get('decision_enabled')} l3={cfg.get('l3_enabled')} knowledge={cfg.get('knowledge_enabled')}"
    lines += [arm_line,
              f"- 句数：{r['n_sentences']}（gold 句 {r['n_gold_sentences']}，gold 编辑 {r['n_gold_edits']}）",
              "",
              "## 总体",
              "",
              "| 指标 | 严格 (op,ref,span) | span 重叠 |",
              "|---|---|---|",
              f"| 预测数 | {r['overall']['n_pred']} | {r['overall']['n_pred']} |",
              f"| TP | {r['overall']['tp_strict']} | {r['overall']['tp_overlap']} |",
              f"| P | {r['overall']['p_strict']} | — |",
              f"| R | {r['overall']['r_strict']} | {r['overall']['r_overlap']} |",
              f"| F{r['beta']:g} | {r['overall']['f_beta']} | — |",
              f"| FP（重叠） | {r['overall']['fp_overlap']} | |",
              f"| 句级门控 F1 | {r['overall']['gate']['f1']} | |",
              "",
              "## 层级归因（级联序：规则 → 决策 → 知识 → L3 → LLM）",
              "",
              "| 层 | 预测 | TP严格 | P | R | Fβ | 召回份额 | FP重叠 | 门控F1 |",
              "|---|---|---|---|---|---|---|---|---|",
              ]
    for name in CASCADE_ORDER:
        l = r["layers"][name]
        lines.append(
            f"| {name} | {l['n_pred']} | {l['tp_strict']} | {l['p_strict']} | "
            f"{l['r_strict']} | {l['f_beta']} | {l['recall_share']} | "
            f"{l['fp_overlap']} | {l['gate']['f1']} |"
        )
    f = r["funnel"]
    lines += [
        "",
        "## 漏斗",
        "",
        f"- LLM 触达率：{f['llm_reach']}（平均 LLM 耗时 {f['avg_llm_ms']}ms）",
        "",
        "| 级联前缀 | 解决 gold 编辑 | 累计解决率 |",
        "|---|---|---|",
    ]
    for c in f["cumulative"]:
        lines.append(f"| {c['prefix']} | {c['resolved']} | {c['rate']} |")
    lines.append("")
    return "\n".join(lines)


# ─────────────────────────────────────────────────────────────────────────────
# FastAPI 服务
# ─────────────────────────────────────────────────────────────────────────────

JOBS: dict = {}
JOBS_LOCK = threading.Lock()
# 全局设置（llm_model_id / 层开关）是 api-server 共享状态：
# 两个 run 任务并发会互相切换臂/开关 → 同时只允许一个 run 任务
RUN_LOCK = threading.Lock()


def _report_path(report_id: str) -> Path:
    # 允许集须覆盖 id 生成端字符集（含消融指纹的 '+'，见 abl_fp）；
    # 只剥离不允许字符（防路径穿越），不得整体改写 id，否则消融报告 404
    return REPORTS_DIR / f"{re.sub(r'[^A-Za-z0-9_.+-]', '', report_id)}.json"


def build_app(server: str | None = None):
    from fastapi import FastAPI, HTTPException
    from fastapi.responses import FileResponse
    from pydantic import BaseModel

    server = (server or os.environ.get("GEC_API") or "http://127.0.0.1:4801").rstrip("/")
    app = FastAPI(title="LangFixer 测评中心")

    class RunRequest(BaseModel):
        benchmark: str
        split: str | None = None
        version: str | None = None  # registry 版本（缺省 = 当前版）
        arm: str = "current"
        mode: str = "capability"  # capability（force_llm）/ funnel（level 2 自然级联）/ rules（level 1 纯规则，无 LLM）
        ablation: dict | None = None  # {"decision": false, "l3": false, "knowledge": false}
        subset: int | None = None
        seed: int = 42
        workers: int = 8
        fresh: bool = False
        # 第三批：批次级冒烟锁 + provider 臂（arm = provider:<identity>[@<实例>]）
        batch_id: str | None = None
        smoke_policy: str = "smoke_then_full"  # smoke_then_full / smoke_only / full
        smoke_subset: int | None = None  # 冒烟抽样量（缺省 SMOKE_N）

    @app.get("/health")
    def health():
        return {"status": "ok", "api_server": server,
                "benchmarks": {k: v["splits"] for k, v in BENCHMARKS.items()}}

    @app.post("/eval/run")
    def run(req: RunRequest):
        if req.benchmark not in BENCHMARKS:
            raise HTTPException(400, f"未知基准: {req.benchmark}（可用: {list(BENCHMARKS)}）")
        if req.split and req.split not in BENCHMARKS[req.benchmark]["splits"]:
            raise HTTPException(400, f"未知 split: {req.split}")
        if req.mode not in ("capability", "funnel", "rules"):
            raise HTTPException(400, "mode 必须是 capability / funnel / rules")
        if req.smoke_policy not in ("smoke_then_full", "smoke_only", "full"):
            raise HTTPException(400, "smoke_policy 必须是 smoke_then_full / smoke_only / full")
        if req.batch_id:
            lock_err = batch_policy_lock(BATCH_FILE, req.batch_id, req.smoke_policy)
            if lock_err:
                raise HTTPException(409, lock_err)
        # 封存物门：registry 解析（缺版即拒）+ arms_banned 执法（E2）在起线程前完成
        try:
            manifest = G.resolve(req.benchmark, req.version)
        except G.RegistryError as e:
            raise HTTPException(400, f"registry: {e}")
        provider = None
        if parse_provider_arm(req.arm):
            try:
                provider = resolve_provider_arm(server, req.arm)
            except ValueError as e:
                raise HTTPException(400, str(e)) from e
        offline = None
        vendor = parse_file_arm(req.arm)
        if vendor is not None:
            offline = resolve_offline_run(req.benchmark, req.split, manifest["digest"], vendor)
            if offline is None:
                raise HTTPException(400, f"文件臂 file:{vendor}：该数据集@digest 尚无已回收交付物"
                                         "（先 /eval/offline/export 导出任务包，交付后"
                                         " /eval/offline/ingest 回收解析）")
        banned = manifest.get("arms_banned") or []
        hit = next((f for f in arm_banned_forms(req.arm, provider) if f in banned), None)
        if hit:
            raise HTTPException(400, f"E2: 臂 {hit} 被数据集 "
                                     f"{req.benchmark}@{manifest['version']} 禁用（arms_banned）")
        if not RUN_LOCK.acquire(blocking=False):
            raise HTTPException(409, "已有评测任务在运行（全局设置互斥）；请等待其完成")
        try:
            job_id = short_id(req.benchmark, req.arm or "", now_iso())
            job = {
                "id": job_id, "status": "pending", "config": None,
                "progress": {"done": 0, "total": 0}, "report_id": None,
                "error": None, "created_at": now_iso(),
            }
            with JOBS_LOCK:
                JOBS[job_id] = job
            cfg = req.model_dump()
            cfg["provider"] = provider  # 路由已解析；run_eval_job 据此分流 detect 路径
            if offline:
                cfg["offline"] = offline
                cfg["mode"] = OFFLINE_MODE  # 文件臂 mode 无语义，与 ingest 写的缓存键对齐
            threading.Thread(target=_run_guarded, args=(job, server, cfg),
                           daemon=True).start()
            return {"job_id": job_id, "status": job["status"],
                    "dataset": {"name": req.benchmark, "version": manifest["version"],
                                "digest": manifest["digest"]}}
        except BaseException:
            RUN_LOCK.release()
            raise

    # ── 离线臂（文件臂）端点（docs/EVAL_PROVIDERS.md §9）──────────────────────

    class OfflineExportRequest(BaseModel):
        benchmark: str
        split: str | None = None
        version: str | None = None
        confirm: bool = False  # 已回收过仍再导出 = 另起一批，需显式确认

    @app.post("/eval/offline/export")
    def offline_export(req: OfflineExportRequest):
        """任务包导出：gold → task.docx（锚点行+原文）+ task_manifest.json（offset 映射）。"""
        if req.benchmark not in BENCHMARKS:
            raise HTTPException(400, f"未知基准: {req.benchmark}（可用: {list(BENCHMARKS)}）")
        try:
            items, _spec, manifest = load_gold(req.benchmark, req.split, req.version)
        except G.RegistryError as e:
            raise HTTPException(400, f"registry: {e}") from e
        reg = _load_json_map(OFFLINE_FILE)
        for rid, run in reg.items():
            if (run.get("benchmark"), run.get("split"), run.get("digest")) \
                    != (req.benchmark, req.split, manifest["digest"]):
                continue
            if run.get("vendors"):
                if not req.confirm:
                    raise HTTPException(409, f"已跑过提醒：数据集@digest 已有已回收任务包 "
                                             f"{rid}（厂商 {sorted(run['vendors'])}）；同批不改，"
                                             "重发新任务包 = 另开一批，需 confirm=true")
                break
        orun_id = short_id("offline", req.benchmark, str(req.split),
                           manifest["digest"], now_iso())
        out_dir = OFFLINE_DIR / orun_id
        m = OA.export_task_package(items, benchmark=req.benchmark,
                                   version=manifest["version"], digest=manifest["digest"],
                                   out_dir=out_dir, sent_id=G.sent_id)
        reg[orun_id] = {"benchmark": req.benchmark, "split": req.split,
                        "version": manifest["version"], "digest": manifest["digest"],
                        "n_samples": m["n_samples"], "exported_at": m["exported_at"],
                        "dir": str(out_dir), "vendors": {}}
        _dump_json_map(OFFLINE_FILE, reg)
        return {"orun_id": orun_id, "n_samples": m["n_samples"],
                "task_docx": str(out_dir / "task.docx"),
                "task_manifest": str(out_dir / "task_manifest.json")}

    class OfflineIngestRequest(BaseModel):
        orun_id: str
        vendor: str
        # 交付物（厂商回传的批注版/修订版 .docx）二选一：base64（UI 上传）或本地路径
        artifact_base64: str | None = None
        artifact_path: str | None = None
        force: bool = False  # gold 已发新版时强行回收（默认拒，E1 同类门）

    @app.post("/eval/offline/ingest")
    def offline_ingest(req: OfflineIngestRequest):
        """交付物回收：原样封存 → 解析修订/批注 → 对齐进臂缓存（与在线臂同管道）。"""
        reg = _load_json_map(OFFLINE_FILE)
        run = reg.get(req.orun_id)
        if run is None:
            raise HTTPException(404, "离线任务包不存在（先 /eval/offline/export）")
        import base64 as _b64
        if req.artifact_base64:
            try:
                data = _b64.b64decode(req.artifact_base64, validate=True)
            except Exception as e:
                raise HTTPException(400, f"artifact_base64 解码失败: {e}") from e
        elif req.artifact_path:
            src = Path(req.artifact_path)
            if not src.exists():
                raise HTTPException(400, f"交付物不存在: {src}")
            data = src.read_bytes()
        else:
            raise HTTPException(400, "artifact_base64 与 artifact_path 至少给一个")
        if not req.force:
            try:
                cur = G.resolve(run["benchmark"], run["version"])
            except G.RegistryError as e:
                raise HTTPException(400, f"registry: {e}") from e
            if cur["digest"] != run["digest"]:
                raise HTTPException(409, f"E1: {run['benchmark']}@{run['version']} 已发新版"
                                         "（digest 与任务包不符）；重导任务包或 force=true")
        artifact_sha = OA.sha256_bytes(data)
        run_dir = Path(run["dir"])
        sealed = run_dir / f"artifact-{arm_slug(req.vendor)}-{artifact_sha.split(':')[-1][:8]}.docx"
        if not sealed.exists():
            sealed.write_bytes(data)  # 原样封存，禁后续改写
        task_manifest = json.loads((run_dir / "task_manifest.json").read_text(encoding="utf-8"))
        parsed = OA.parse_vendor_docx(data)
        aligned = OA.align(parsed, task_manifest)
        fp = OA.offline_fingerprint(run["digest"], artifact_sha)
        arm = f"file:{req.vendor}"
        cpath = cache_path(run["benchmark"], run.get("split"), arm_slug(arm), None,
                           OFFLINE_MODE, None, digest8=G.digest8(run["digest"]),
                           endpoint_fp=fp)
        CACHE_DIR.mkdir(parents=True, exist_ok=True)
        n_props = 0
        with open(cpath, "w", encoding="utf-8") as f:
            for smp in task_manifest["samples"]:
                row = aligned["rows"].get(smp["sid"], {"proposals": [], "comments": [],
                                                       "format_revisions": 0})
                text = smp["text"]
                # 解析器产字符坐标 span；生产/gold 打分全程 UTF-8 字节坐标（同蜜度
                # adapter「回到字节坐标」口径），落缓存前统一换算
                errors = [{"original": p["original"], "correction": p["correction"],
                           "span": [len(text[:a].encode("utf-8")) for a in p["span"]],
                           "source": "provider",
                           "type": p["type"], "explanation": p["explanation"]}
                          for p in row["proposals"]]
                rec = {"text": text, "errors": errors,
                       "preds": to_pred_edits(errors),
                       "llm_ran": False, "llm_ms": 0,
                       "raw": {"comments": row["comments"],
                               "format_revisions": row["format_revisions"]},
                       "offline": {"orun_id": req.orun_id, "vendor": req.vendor,
                                   "artifact_sha256": artifact_sha,
                                   "downgraded": sum(1 for p in row["proposals"]
                                                     if not p["located"])},
                       "ts": now_iso()}
                n_props += len(row["proposals"])
                f.write(json.dumps(rec, ensure_ascii=False) + "\n")
        (run_dir / f"aligned-{arm_slug(req.vendor)}.json").write_text(
            json.dumps({"downgraded": aligned["downgraded"],
                        "unattributed": aligned["unattributed"],
                        "anchorless": aligned["anchorless"],
                        "n_windows": aligned["n_windows"],
                        "n_samples": aligned["n_samples"]},
                       ensure_ascii=False, indent=1), encoding="utf-8")
        run.setdefault("vendors", {})[req.vendor] = {
            "artifact_sha256": artifact_sha, "sealed": str(sealed),
            "ingested_at": now_iso(), "cache_file": str(cpath), "endpoint_fp": fp,
            "parser_version": OA.PARSER_VERSION, "n_proposals": n_props,
            "downgraded": len(aligned["downgraded"]),
            "unattributed": len(aligned["unattributed"]),
            "format_revisions": len(parsed["format_revisions"])}
        _dump_json_map(OFFLINE_FILE, reg)
        return {"orun_id": req.orun_id, "vendor": req.vendor,
                "artifact_sha256": artifact_sha, "n_proposals": n_props,
                "downgraded": len(aligned["downgraded"]),
                "unattributed": len(aligned["unattributed"]),
                "windows": f"{aligned['n_windows']}/{aligned['n_samples']}",
                "arm": arm}

    @app.get("/eval/offline/runs")
    def offline_runs():
        return _load_json_map(OFFLINE_FILE)

    @app.get("/eval/offline/package/{orun_id}")
    def offline_package(orun_id: str):
        """任务包下载：该批次 task.docx（交厂商修订/批注用）。

        文件名带基准与批次号，与台账行一一对应；目录优先用台账封存的
        绝对路径（run["dir"]），缺失时按 OFFLINE_DIR/<orun_id> 重建。
        """
        reg = _load_json_map(OFFLINE_FILE)
        run = reg.get(orun_id)
        if run is None:
            raise HTTPException(404, f"任务包不存在: {orun_id}")
        base = Path(run.get("dir") or (OFFLINE_DIR / orun_id))
        path = base / "task.docx"
        if not path.exists():
            raise HTTPException(404, f"task.docx 缺失: {path}")
        return FileResponse(
            path,
            media_type="application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            filename=f"task-{run.get('benchmark', 'task')}-{orun_id}.docx",
        )

    @app.get("/eval/job/{job_id}")
    def job_status(job_id: str):
        job = JOBS.get(job_id)
        if job is None:
            raise HTTPException(404, f"任务不存在: {job_id}")
        return job

    @app.get("/eval/reports")
    def reports():
        if not REPORTS_DIR.exists():
            return {"reports": []}
        out = []
        for p in sorted(REPORTS_DIR.glob("*.json"), reverse=True):
            try:
                r = json.loads(p.read_text(encoding="utf-8"))
                out.append({
                    "id": r["id"], "ts": r["ts"], "benchmark": r["benchmark"],
                    "split": r.get("split"), "arm": r["arm"], "mode": r["mode"],
                    "ablation": r.get("ablation"),
                    "n_sentences": r.get("n_sentences"),
                    "n_gold_edits": r.get("n_gold_edits"),
                    "version": (r.get("dataset") or {}).get("version"),
                    "digest": (r.get("dataset") or {}).get("digest"),
                    "contamination": (r.get("dataset") or {}).get("provider_contamination"),
                    "fingerprint": (r.get("provider") or {}).get("fingerprint"),
                    "latency_ms_p95": (r.get("provider") or {}).get("latency_ms_p95"),
                    "gaps": (r.get("provider_gaps") or {}).get("count"),
                    "smoke_only": r.get("smoke_only"),
                    "superseded_by": (
                        G.superseded_by(r["benchmark"], r["dataset"]["digest"])
                        if (r.get("dataset") or {}).get("digest") else None),
                    "f_beta": r.get("overall", {}).get("f_beta"),
                    "p_strict": r.get("overall", {}).get("p_strict"),
                    "r_strict": r.get("overall", {}).get("r_strict"),
                    "llm_reach": r.get("funnel", {}).get("llm_reach"),
                })
            except (json.JSONDecodeError, KeyError):
                continue
        return {"reports": out[:200]}

    @app.get("/eval/report/{report_id}")
    def report(report_id: str):
        p = _report_path(report_id)
        if not p.exists():
            raise HTTPException(404, f"报告不存在: {report_id}")
        return json.loads(p.read_text(encoding="utf-8"))

    @app.get("/eval/compare")
    def compare(ids: str):
        # 版本门（E5/C02）：任一报告缺 gold 指纹或指纹不一致 → 拒并排
        parts = [s.strip() for s in ids.split(",") if s.strip()]
        if len(parts) < 2:
            raise HTTPException(400, "ids 需逗号分隔的至少 2 个报告 id")
        reps = []
        for rid in parts:
            p = _report_path(rid)
            if not p.exists():
                raise HTTPException(404, f"报告不存在: {rid}")
            reps.append(json.loads(p.read_text(encoding="utf-8")))
        fp = [(r.get("id"), (r.get("dataset") or {}).get("digest")) for r in reps]
        lack = [i for i, d in fp if not d]
        if lack:
            raise HTTPException(400, f"E5: 报告缺 gold 指纹，无法确认同版本: {lack}")
        uniq = {d for _, d in fp}
        if len(uniq) > 1:
            raise HTTPException(400, "E5: gold digest 不一致，跨版本拒绝并排: "
                                     + json.dumps(dict(fp), ensure_ascii=False))
        # C03 增量列底稿：基线（current 臂）keys 侧文件存在时，其余臂给增量召回/FP/一致率
        base_rows = None
        for r in reps:
            if r["arm"] == "current":
                kp = REPORTS_DIR / f"{r['id']}.keys.jsonl"
                if kp.exists():
                    base_rows = _load_keys(kp)
                break
        entries = []
        for r in reps:
            e = {"id": r["id"], "benchmark": r["benchmark"],
                 "split": r.get("split"), "arm": r["arm"], "mode": r["mode"],
                 "version": r["dataset"].get("version"),
                 "digest": r["dataset"]["digest"],
                 "n_gold_edits": r["dataset"].get("n_gold_edits"),
                 "f_beta": r.get("overall", {}).get("f_beta"),
                 "p_strict": r.get("overall", {}).get("p_strict"),
                 "r_strict": r.get("overall", {}).get("r_strict"),
                 "contamination": (r.get("dataset") or {}).get("provider_contamination"),
                 "fingerprint": (r.get("provider") or {}).get("fingerprint"),
                 "latency_ms_p95": (r.get("provider") or {}).get("latency_ms_p95"),
                 "smoke_only": r.get("smoke_only")}
            if r["arm"] == "current":
                e["baseline"] = True
            elif base_rows is not None:
                kp = REPORTS_DIR / f"{r['id']}.keys.jsonl"
                e.update(arm_delta(base_rows, _load_keys(kp)) if kp.exists() else
                         {"incremental_recall": None, "incremental_fp": None,
                          "consistency": None})
            entries.append(e)
        return {"comparable": True, "digest": uniq.pop(), "reports": entries}

    return app


def _run_guarded(job: dict, server: str, cfg: dict):
    """run 任务包装：无论成败释放全局互斥锁。"""
    try:
        run_eval_job(job, server, cfg)
    finally:
        RUN_LOCK.release()


# ─────────────────────────────────────────────────────────────────────────────
# 自检（合成数据，无网络）
# ─────────────────────────────────────────────────────────────────────────────

def selftest():
    # 2 句（1 有错 1 干净）：规则严格命中 gold 编辑 1；决策层同 span 非严格（重叠 FP）；
    # LLM 严格命中编辑 2 + 1 个 FP；L3 对干净句误报 1
    sentences = [
        {
            "src": "他作天很冷",
            "gold": [
                {"op": "S", "src": "作", "ref": "做", "span": [1, 4]},
                {"op": "I", "src": "", "ref": "，", "span": [4, 4]},
            ],
            "preds": [
                {"op": "S", "src": "作", "ref": "做", "span": [1, 4], "source": "rule"},
                {"op": "S", "src": "作", "ref": "坐", "span": [1, 4], "source": "decision"},
                {"op": "I", "src": "", "ref": "，", "span": [4, 4], "source": "llm"},
                {"op": "S", "src": "天", "ref": "天", "span": [4, 7], "source": "llm"},
            ],
            "llm_ran": True, "llm_ms": 1200,
        },
        {
            "src": "无误句",
            "gold": [],
            "preds": [{"op": "S", "src": "无", "ref": "有", "span": [0, 3], "source": "feature"}],
            "llm_ran": False, "llm_ms": 0,
        },
    ]
    assert abl_fp(None) == "none"
    assert abl_fp({"l3": False}) == "l3-off"
    assert abl_fp({"knowledge": False}) == "know-off"
    assert abl_fp({"decision": False, "knowledge": False}) == "dec-off+know-off"
    # JFLEG 坐标系：gold S/D span 含尾随空白、插入锚点=下词起点（make_gold.py 口径），
    # 生产 diff 预测词界精确——strict 必须空白不敏感，否则英文 strict 恒 0（11-12 定版根因）
    en = [{
        "src": "I go home yesterday . ",
        "gold": [
            {"op": "S", "src": "go", "ref": "went", "span": [2, 5]},     # go=2..4 + 尾随空白
            {"op": "I", "src": "", "ref": "back", "span": [10, 10]},     # 锚在 yesterday 起点
        ],
        "preds": [
            {"op": "S", "src": "go", "ref": "went", "span": [2, 4], "source": "llm"},
            {"op": "I", "src": "", "ref": "back", "span": [9, 9], "source": "llm"},  # 锚在 home 词尾
        ],
        "llm_ran": True, "llm_ms": 1,
    }]
    o_en = score_sentences(en, beta=0.5)["overall"]
    assert o_en["tp_strict"] == 2 and o_en["fp_strict"] == 0, o_en
    r = score_sentences(sentences, beta=0.5)
    o = r["overall"]
    assert o["n_pred"] == 5, o
    assert o["tp_strict"] == 2, o
    assert abs(o["p_strict"] - 0.4) < 1e-9, o
    assert abs(o["r_strict"] - 1.0) < 1e-9, o
    assert o["tp_overlap"] == 3, o  # 编辑 1 被 rule+decision 各命中、编辑 2 被 llm 插入命中
    assert o["fp_overlap"] == 2, o  # llm 的 [4,7]（与零宽 [4,4] 相邻不算重叠）+ feature 干净句误报
    assert o["gate"]["tp"] == 1 and o["gate"]["fp"] == 1, o["gate"]
    assert r["layers"]["rule"]["tp_strict"] == 1 and r["layers"]["rule"]["n_pred"] == 1
    assert r["layers"]["decision"]["tp_strict"] == 0 and r["layers"]["decision"]["fp_strict"] == 1
    # llm：插入严格命中编辑 2；[4,7] 与零宽 gold 相邻不算重叠 → 只计 fp_overlap
    assert r["layers"]["llm"]["tp_strict"] == 1 and r["layers"]["llm"]["fp_strict"] == 0
    assert r["layers"]["llm"]["fp_overlap"] == 1
    assert r["layers"]["rule"]["recall_share"] == 0.5, r["layers"]["rule"]
    assert r["layers"]["llm"]["recall_share"] == 0.5, r["layers"]["llm"]
    assert r["funnel"]["llm_reach"] == 0.5, r["funnel"]
    assert r["funnel"]["cumulative"][-1]["rate"] == 1.0, r["funnel"]["cumulative"]
    assert r["funnel"]["cumulative"][0]["rate"] == 0.5  # 仅规则解决编辑 1
    # registry 迷你断言：纯函数 + tempfile，**不得**读写 datasets/registry/
    import tempfile
    g_items = [{"split": "t", "src": "他作天很冷",
                "edits": [{"op": "S", "src": "作", "ref": "做", "span": [1, 4]}]},
               {"split": "t2", "src": "无误句", "edits": []}]
    d1 = G.digest_of(g_items)
    assert d1 == G.digest_of(json.loads(json.dumps(g_items, ensure_ascii=False)))  # 稳定
    assert G.digest8(d1) == d1.split(":")[1][:8] and len(G.digest8(d1)) == 8  # 缓存键短哈希
    assert G.splits_of(g_items) == ["t", "t2"]
    with tempfile.TemporaryDirectory() as td:
        gp = Path(td) / "g.json"
        gp.write_text(json.dumps(g_items, ensure_ascii=False), encoding="utf-8")
        m = {"name": "t", "version": "v1", "gold_file": str(gp), "digest": d1,
             **G.counts_of(g_items)}
        assert G.verify_digest(m) == [], G.verify_digest(m)
        tam = json.loads(json.dumps(g_items))
        tam[0]["edits"][0]["ref"] = "坐"  # 篡改 gold：digest 必须拒绝（E1）
        gp.write_text(json.dumps(tam, ensure_ascii=False), encoding="utf-8")
        probs = G.verify_digest(m)
        assert len(probs) == 1 and "digest 不符" in probs[0], probs
    ids_a = G.build_ids(g_items)
    revised = json.loads(json.dumps(g_items))
    revised[0]["edits"][0]["ref"] = "坐"  # 同句改标注 → 修订（id 不变、编辑哈希变）
    ids_b = G.build_ids([revised[0], {"split": "t", "src": "这是新增句", "edits": []},
                         revised[1]])
    dd = G.diff_ids(ids_a, ids_b)
    assert dd["n_added"] == 1 and dd["n_changed"] == 1 and dd["n_removed"] == 0, dd
    assert G.sent_id(g_items[0]["src"]) in dd["changed"]  # 同句改标注 = 修订
    assert G.sent_id("x") == G.sent_id("x") and G.sent_id("x") != G.sent_id("y")
    cp = cache_path("mucgec", "dev", "current", None, "capability", None, digest8="deadbeef")
    assert cp.name == "mucgec_dev_current_none_capability_deadbeef.jsonl", cp.name
    # 第三批：provider 臂解析/slug/E2 双形态/缓存端点指纹/批次冒烟锁/冒烟标记/增量纯函数
    assert parse_provider_arm("current") is None and parse_provider_arm("cec3") is None
    assert parse_provider_arm("provider:midu") == ("midu", None)
    assert parse_provider_arm("provider:midu@ep1") == ("midu", "ep1")
    assert arm_slug("provider:midu@ep1") == "provider-midu-ep1"
    assert re.sub(r"[^A-Za-z0-9_.+-]", "", arm_slug("provider:midu@ep1")) == arm_slug("provider:midu@ep1")
    assert arm_banned_forms("provider:midu@ep1", {"identity": "midu", "arm_name": "provider:midu@ep1"}) \
        == ["provider:midu@ep1", "provider:midu"]
    cp2 = cache_path("cscd", "cscd", arm_slug("provider:midu@ep1"), None, "funnel",
                     digest8="abcd1234", endpoint_fp="0123456789ab")
    assert cp2.name == "cscd_cscd_provider-midu-ep1_none_funnel_abcd1234_0123456789ab.jsonl", cp2.name
    with tempfile.TemporaryDirectory() as td:
        bp, sp = Path(td) / "b.json", Path(td) / "s.json"
        assert batch_policy_lock(bp, "b1", "smoke_then_full") is None
        assert batch_policy_lock(bp, "b1", "smoke_then_full") is None  # 同批锁定不改
        lock_msg = batch_policy_lock(bp, "b1", "full")
        assert lock_msg and "已锁定" in lock_msg, lock_msg
        assert not smoke_passed_get(sp, "ab" * 6)
        smoke_passed_mark(sp, "ab" * 6, "job1")
        assert smoke_passed_get(sp, "ab" * 6) and not smoke_passed_get(sp, "cd" * 6)
    rows_a = {"s1": {"sid": "s1", "gold": [["S", "做", [1, 4]]], "pred": [["S", "做", [1, 4]]]},
              "s2": {"sid": "s2", "gold": [["D", "", [5, 8]]], "pred": []}}
    rows_b = {"s1": {"sid": "s1", "gold": [["S", "做", [1, 4]]], "pred": [["S", "做", [1, 4]]]},
              "s2": {"sid": "s2", "gold": [["D", "", [5, 8]]],
                     "pred": [["D", "", [5, 8]], ["S", "地", [9, 12]]]},
              "s9": {"sid": "s9", "gap": "HTTP 503", "gold": [], "pred": []}}
    dl = arm_delta(rows_a, rows_b)
    assert dl == {"incremental_recall": 0.5, "incremental_recall_n": 1,
                  "incremental_fp": 1, "consistency": 0.5}, dl
    assert arm_delta(rows_a, {"s9": {"sid": "s9", "gap": "x", "gold": [], "pred": []}}) is None
    si = smoke_phase_items(g_items, None, 42, "mucgec", None)
    assert si == smoke_phase_items(g_items, None, 42, "mucgec", None) and len(si) == 2
    sf = scorer_fingerprint()
    assert sf["digest"].startswith("sha256:") and isinstance(sf["commit"], str), sf
    md = render_markdown({
        "id": "t", "benchmark": "mucgec", "split": "dev", "lang": "zh", "beta": 0.5,
        "arm": "cec3", "mode": "capability", "ablation": None,
        "config": {"llm_model": "m", "decision_enabled": True, "l3_enabled": True, "knowledge_enabled": True},
        "n_sentences": 2, "n_gold_sentences": 1, "n_gold_edits": 2,
        "overall": o, "layers": r["layers"], "funnel": r["funnel"],
    })
    assert "## 层级归因" in md and "| llm |" in md
    print("selftest 通过")
    print(f"  overall: P={o['p_strict']} R={o['r_strict']} F0.5={o['f_beta']} 门控F1={o['gate']['f1']}")
    for name in CASCADE_ORDER:
        l = r["layers"][name]
        if l["n_pred"]:
            print(f"  {name:<10} pred={l['n_pred']} TP严格={l['tp_strict']} 份额={l['recall_share']}")


def main():
    ap = argparse.ArgumentParser(description="测评中心服务（进化中心 P0）")
    ap.add_argument("--port", type=int, default=int(os.environ.get("EVAL_PORT", "4807")))
    ap.add_argument("--selftest", action="store_true", help="合成数据自检（无网络）")
    args = ap.parse_args()
    if args.selftest:
        selftest()
        return
    import uvicorn
    uvicorn.run(build_app(), host="127.0.0.1", port=args.port, log_level="warning")


if __name__ == "__main__":
    main()