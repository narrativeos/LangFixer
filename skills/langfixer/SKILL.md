---
name: langfixer
description: Drive LangFixer (中/英/日语法检测与教学引擎) from the terminal and HTTP — one-command bootstrap on a fresh machine, config apply/show, doctor self-check, one-line detect against the local API, and the /gec/detect API surface with three-level response. Use when the user asks to install, configure, health-check, smoke-test, or call LangFixer, to run its grammar detection, to evaluate its rules, or to deploy/update it.
metadata:
  repo: narrativeos/LangFixer
---

# langfixer — LangFixer 智能体接入

LangFixer 是「会教你为什么做错的语法检查器」：中 / 英 / 日检测 + 归因 + 分级教学。
本技能覆盖智能体最常用的四个面：**一条命令起步**、**配置**、**自检**、**调用检测**。

## 新机器从零

三条 raw 面任选（内容同一份；国内网络 atomgit 直连快；Gitea 面是事实源侧，
匿名 HTTP 只读关闭，公网/匿名用户走前两条）：

```bash
curl -fsSL https://atomgit.com/futuremeng/LangFixer/raw/branch/main/install.sh | bash
# 或 https://raw.githubusercontent.com/narrativeos/LangFixer/main/install.sh
# 或 https://gitea.jiulu.ltd/narrativeos/LangFixer/raw/branch/main/install.sh
```

install.sh 做五件事，全部幂等：选镜像面 clone（atomgit 优先，回退 github）→
缺 Rust 就装 rustup → `./setup.sh local`（本机形态：API :4801 + 前端 :4805；
无 node 时前端自动跳过，不阻断）→ `langfixer` 软链进 `~/.local/bin` 并补 PATH →
`langfixer doctor` 自检收尾。装完的标准闭环：

```bash
langfixer doctor                              # 看红绿与建议
echo '{"offline_mode": true}' | langfixer config apply --stdin   # 纯离线起步（可选）
langfixer skill install all                   # 把本技能装进本机各智能体目录
langfixer detect "他做事很任信。" --json       # 冒烟
langfixer doctor --json                       # 验绿收工
```

服务器形态（自部署到内网机器）：`LANGFIXER_SERVER=1` 重跑 install.sh 或直接在
仓库里 `./setup.sh server`；目标机与地址经 `LF_SSH / LF_URL / LF_DIR / LF_SRC /
LF_PORT` 等环境变量透传（约定见 `scripts/deploy-common.sh` 与
`deploy/gateway/README.md`）。**install.sh 不写死任何端点默认值**——配置以仓内
`langfixer-settings.json` 现有约定为准。

## langfixer 命令

| 命令 | 用途 |
| --- | --- |
| `langfixer config apply <file.json\|--stdin>` | 深合并写入 `langfixer-settings.json`：原子写、**未知键全保留**、层启用时校验必填字段、apiKey 打码回显 |
| `langfixer config show [--json]` | 打码视图（`detail.settings_masked`）；无 settings 文件时报 `exists: false` 不报错 |
| `langfixer doctor [--json]` | 分步自检：repo → settings → api → 冒烟 → hanlp/decision/l3/llm/embedding 可达性；`offline_mode=true` 时外部层标 `skipped` 而非 `fail` |
| `langfixer skill install <agent\|all> [--dir D]` | 把本技能装进 `~/.agents/skills`（Codex/OpenCode/Cursor/Gemini/Copilot/dsh 共读）及探测到的 claude/windsurf/openclaw 目录 |
| `langfixer detect <text> [--lang zh\|en\|ja] [--level n] [--json]` | 一行打本机 API（:4801）纠错；lang 缺省按字符自动判（CJK→zh，假名→ja，其余→en） |
| `langfixer version` / `--help` | 版本与用法 |

**JSON 信封统一**：成功 `{"status":"ok","command":…,"summary":…,"detail":{…}}`，
失败 `{"status":"error","code":…,"message":…,"suggestion":…,"detail":{…}}`。
`code` 是稳定机器码（`message` 只给人读，程序判断只看 `code`）。
退出码：`0` ok / doctor 全绿；`1` error（用法、校验失败、doctor 有红）。

**稳定码表**：`repo_missing` · `settings_invalid` · `invalid_json` ·
`missing_required_field` · `api_unreachable` · `smoke_gated` · `smoke_bad_response` ·
`smoke_unreachable` · `hanlp_unreachable` · `decision_unreachable` · `l3_unreachable` ·
`llm_unreachable` · `llm_key_rejected` · `embedding_unreachable` · `gated` ·
`detect_failed` · `bad_lang` · `copy_failed` · `doctor_failed`。

## 配置结构（langfixer-settings.json）

仓根 `langfixer-settings.json`（纯文本 JSON，运行时文件；`GEC_SETTINGS_FILE` 可改路径）。
优先级：设置文件 > 环境变量 > 内置默认（`docs/OPERATIONS.md` 有完整矩阵）。最小示例：

```json
{
  "offline_mode": true,
  "llm": { "base_url": "http://内网网关/v1", "api_key": "…", "model": "…", "timeout_secs": 300 },
  "decision": { "endpoint": "http://127.0.0.1:4804", "enabled": true },
  "l3": { "endpoint": "http://127.0.0.1:4806", "enabled": true }
}
```

校验规则（config apply 强制）：`llm.api_key` 非空（= 服务启用）时 `base_url`/`model`
必填；`embedding.endpoint` 非空时 `api_key`/`model` 必填；`decision`/`l3` 启用时
`endpoint` 必填。顶层各段：`hanlp_endpoint` · `llm` · `offline_mode` ·
`tables_dir` · `lexicons_dir` · `decision` · `l3` · `embedding` · `media` ·
`doc_jobs` · `providers` 等——**不在上表的未知键 apply 时原样保留**。

## API 面（api-server，默认 :4801）

```bash
curl -s http://127.0.0.1:4801/gec/detect -H 'content-type: application/json' \
  -d '{"lang":"zh","text":"他做事很任信。","level":1}'
```

- `POST /gec/detect` — 请求 `{lang, text, level?, force_llm?, refresh?}`；响应
  `{errors[], decision_abstained?, timings?, layers[], quality?, …}`。本机网关形态
  带鉴权门：超管密钥在 `<repo>/.dev/gateway.env` 的 `LANGFIXER_ADMIN_TOKEN`
  （`langfixer detect` 已自动读取并带 Bearer）。
- 其余常用：`GET /gec/settings` / `PUT /gec/settings`（设置读写）、
  `GET /gec/languages`、`POST /gec/explain`（讲解）、`GET /gec/deps`（外部依赖监督）、
  `GET /auth/whoami`（最轻探活）。全表见 `docs/API.md`。

## 网关鉴权与令牌（OneDesk 审校通道 / MCP 客户端）

外部调用方（OneDesk 的 AI 审校通道、MCP 客户端）访问 LangFixer 用**评审令牌**
`lf_<40hex>`：超管经 `POST /admin/tokens` 按调用方签发，**明文令牌只在签发响应出现
一次**，库中只存 SHA-256 摘要——抄丢了只能吊销重发（revoke 连带踢掉该令牌全部在途
会话，吊销即断）。**OneDesk 审校通道与 MCP（`POST /mcp`）共用同一枚令牌**：web 与
MCP 面挂同一套鉴权 middleware、同一张令牌表与同一本配额账，不必为两边各备一份凭证。

- **登录门默认开**：单机形态登录门开启时，未验证的业务请求一律 401 + `login_required`；
  设 `LANGFIXER_LOGIN=0` 回「零变化」直通——业务端点全开放，**只有设置写入**在 owner
  认领后仍要求已验证凭证；`/admin/*` 不受直通影响，永远只认超管 Bearer。网关形态
  （`LANGFIXER_GATEWAY=1`）则是全部业务端点要求评审令牌。桌面端 `invoke` 不走 HTTP，
  两种形态都完全不受门禁影响。
- **签发**：「给外部调用方发令牌」的等价段落（含 curl 示例与 `label` / `quota_chars`
  参数）见 `docs/GATEWAY_AUTH.md` 的「管理面速查」，此处不复制；签发后把响应里那唯一
  一次出现的明文抄进分发记录。
- **调用**：带 `Authorization: Bearer lf_<40hex>` 请求业务端点即可（超管密钥 Bearer
  与评审令牌走同一校验；超管只达 `/admin/*`，评审令牌打 admin 一律 403）。

## 三级响应（level 1 / 2 / 3）

`level 1` 规则层（+ 决策模型，若启用）——纯离线可用；`level 2` = 1 + 决策模型明确
弃权时 LLM 兜底；`level 3` = 1 + 无条件全文 LLM（漏报兜底）。level 2/3 触发 LLM 但
未配置时返回 503。缺省 level 1。

## doctor 用法

`langfixer doctor --json` 是机器判定的入口：读 `detail.overall.ok` 定总红绿，
读 `detail.steps[]` 的 `name/status(ok|fail|skipped)/code/suggestion` 定下一步。
外部层可达性：api :4801、hanlp、decision :4804、l3 :4806、llm/embedding 端点；
冒烟固定样例句 `She go to school yesterday.` 走真实 `POST /gec/detect` 验返回结构。
decision/l3 没起时可用仓内 mock 过门：
`VEGAML_MOCK=1 python3 decision-model/server.py` 与
`FEATURE_MOCK=1 python3 feature-model/server.py`。

## 部署与日常更新

- 本机：`./setup.sh local` 首装；`./update.sh local` 重编译重启（几秒级）。
- 服务器：`./setup.sh server` 首装；`./update.sh server` 铺二进制 + 前端 + 资产，
  失败自动回滚；`--no-web / --no-assets` 减量。
- 发布：`./scripts/release.sh` → `./scripts/publish.sh`（多源推送，见
  `docs/RELEASING.md`）。

## 评测

```bash
cargo run --release -p gec-eval                                        # 规则层金集（离线确定性）
cargo run --release -p gec-eval -- --check datasets/eval_reports/baseline_rules.json   # CI 回归门
cargo test --workspace                                                 # 全量测试
```