# ⑤ fluency 通道 · UI 层对接核查报告（上生产前）

核查日期：2026-12-12（主人要求「把 LangFixer 的 UI 层面的对接过一遍」）。
背景：fluency 通道刚上生产（commit `6f6acca`：生产默认切 fluency，
`GEC_FLUENCY_ENABLED` 缺省开、`GEC_FLUENCY_MARGIN=1.0` nat 定案线，api-server
level 1 挂 LLM 引擎使 ⑤ 默认执行，灰区复查路由）。本报告逐条核查 UI 层面到
生产路径的四条链，明显小缺口当场修掉，结构性缺口只列清单。

## 一、逐条结论表

### 1. 配置链

| 核查点 | 核查前 | 处置 |
|---|---|---|
| `deploy/gateway/langfixer.env.example` 开关与阈值齐备（ENABLED / MARGIN / ENDPOINT / MODEL / API_KEY / TIMEOUT） | 通 | — |
| `GEC_FLUENCY_ENABLED` / `GEC_FLUENCY_MARGIN` 后端真收到 | 通（引擎每次调用读 env，重启级生效） | — |
| `GEC_FLUENCY_ENDPOINT / MODEL / API_KEY / TIMEOUT_SECS` 后端真收到 | **断**——env 只有 CLI 路径 `FluencyScorer::from_env` 读，生产路径 ⑤ 打分器恒从 LLM 引擎（设置面）配置构建，这四个 env 是死配置，与文档承诺（「打分端点独立配置，缺省回落主 LLM 端点」）不符 | **修**：`FluencyScorer::with_env_overrides()`（`gec-core/src/fluency.rs`）在引擎接线处生效——显式设置覆盖对应字段、未设保持引擎基线；新增单测 `env_overrides_prefer_fluency_vars` |
| 设置页 / 运营台 / 桌面端有 ⑤ 对应入口 | **断**——`GET /gec/settings` 无 fluency 块，设置页无任何呈现位，开关只能改 env 文件 | **修（只读）**：两端 `SettingsResponse` 增 `fluency` 视图（enabled / margin / 生效端点 / 生效模型；端点解析 `fluency::effective_endpoint_model` 两端共用）；设置页「AI 复查（LLM）」段增只读展示行（生效态标签 + 边际 + 回落端点 + env 调整口径） |
| 默认值一致性（UI 呈现 vs 引擎缺省） | 修后通——前端缺 fluency 上报时按「开 / 1.0 nat」呈现，与引擎缺省一致 | 修时保证 |
| 开关 / 边际在设置页热改 | 断（引擎读进程 env，PUT 进不了 env） | 结构性 → 建议 ③ |

### 2. 展示链

| 核查点 | 核查前 | 处置 |
|---|---|---|
| 候选按 fluency 排序后用户看到什么 | 半通——`suggestions` 列表顺序即重排后顺序、`correction` 同步最优候选，展示本身成立；但无「此错误经 fluency 重排」标注 | 结构性 → 建议 ① |
| 剔错（原文更顺者剔错）标注 | 半通——被剔错误直接从 `errors` 消失；「检测路径」里 `layers` 含 fluency 行（found = 剔错数）但 `plainLayerLabel` 未收录，泄漏原始键名 `fluency` 到界面 | **修**：`PLAIN_LAYER_LABELS` 收录 `fluency: '流畅性复核'`（+2 单测）；汇总标注 → 建议 ② |
| ⑤ 阶段事件在进度条的呈现位 | 半通——⑤ 在 Start 计划骨架里，但 `STAGE_META` 未收录，节点显示裸键名 `fluency`、无 ⑤ 编号；且 ⑤ 未定案会阻塞 ③ 的 running 显示（level 2/3 计划序里 ⑤ 在 ③ 后，旧口径 `s.key !== 'llm'` 全量过滤受害）——这是 `6f6acca` 带上的既有显示 bug | **修**：`STAGE_META` 收录 `fluency: { no: '⑤', label: '流畅性复核' }`；③-T / ③ 的「前序全部落定」改按**计划序**判定，⑤ 增推进位特例（前序落定 → running）；+4 单测（含 ⑤ 在 ③ 前 / 后两个场景） |
| 灰区复查路由的结论呈现位 | 断——⑤ 路由送 LLM 定向复查的命中混入常规错误列表（归因 `llm`），无「N 处灰区经 AI 定向复查」的专门呈现位 | 结构性 → 建议 ④ |

### 3. 触发链

| 核查点 | 核查前 | 处置 |
|---|---|---|
| web-ui 工作台缺省 level 走生产默认 | 通——store 草稿缺省 level 1（仅 2/3 白名单），`api.detect` / `api.analyze` 缺省 1，无写死旧 level / 旧参数 | — |
| api-server level 1 挂 ⑤（生产默认路径） | 通（`6f6acca` 已做：`fluency::enabled()` 且 LLM 已配置时挂引擎；③ 不触发） | — |
| 桌面端 level 1 挂 ⑤ | **断**——桌面端 level 1 恒传 `None`（生产前的旧行为），⑤ 只在 level 2/3 / force 时随 LLM 引擎挂上；与 api-server 生产默认口径分叉 | **修**：`desktop-app/src/commands/detect.rs` 与 api-server 同口径——`fluency::enabled()` 时挂 LLM 引擎，③ / 灰区路由仍在引擎内门控 |
| 缓存 / 历史纪律一致性 | 通——⑤ 打分运行不进 LRU、历史复用保留；桌面端历史落库口径同 api-server（无进程级 LRU，历史复用允许 ⑤ 结果） | — |
| 其他 UI 入口的 level 路由 | 通——载体审校（media）自带 level 选择器（缺省 3，独立产品面）；文档作业（doc-jobs）走独立分块管线不经 level 路由 | — |
| level 1 超时预算 | 半通——level 1 现在可能含 ⑤ 的多次 LLM 打分调用，Web 侧超时仍 60s，长文本 + 多错误时可能贴线 | 建议 ⑤ |

### 4. 文档链

| 核查点 | 核查前 | 处置 |
|---|---|---|
| README 三级响应表 level 1 行 vs 实际行为 | 通（⑤ 默认触发、剔错 + 排序 + 灰区路由描述与代码一致） | — |
| EVOLUTION 2026-12-12 生产条目 vs 实际行为 | 通（配置表 / 验收 / 遗留记录准确）；本次核查修复另立增补条目 | 增补 |
| `docs/DETECT_PIPELINE.md` 回传契约 | 断——§5 `layers` 枚举缺 `fluency`；§7 无 ⑤ 阶段事件条目（代码注释还引用着该文档） | **修**：§5 枚举补 `|fluency`；§7 增 ⑤ 事件契约条目（三态语义、剔错/排序/路由的结果归属、计划序位置） |
| env.example 注释 vs 实态 | 断——「打分端点缺省回落 LLM_*」此前是未接线的承诺 | **修**（随配置链接线一并改注释） |

## 二、修了什么（本次 commit）

| 文件 | 改动 |
|---|---|
| `gec-core/src/fluency.rs` | 新增 `FluencyScorer::with_env_overrides()`（⑤ 打分端点 env 覆盖接线）与 `fluency::effective_endpoint_model()`（设置屏展示共用解析）；+1 单测 |
| `gec-core/src/engine.rs` | ⑤ 打分器构建处接 `.with_env_overrides()` |
| `desktop-app/src/commands/detect.rs` | 桌面端 level 1 与 api-server 同口径挂 ⑤ |
| `desktop-app/src/commands/settings.rs` | `SettingsResponse` 增 `fluency` 视图（与 api-server 同构） |
| `api-server/src/routes/settings.rs` | `SettingsResponse` 增 `FluencySettingsView`（只读；开关 / 边际经 env） |
| `web-ui/src/lib/labels.ts` | `PLAIN_LAYER_LABELS` 收录 ⑤（检测路径不再泄漏 `fluency` 键名）；+2 单测 |
| `web-ui/src/lib/pipeline.ts` | `STAGE_META` 收录 ⑤；③-T / ③ 推进位改按计划序判定（修 ⑤ 阻塞 ③ running 的既有 bug）；⑤ 增推进位；+4 单测 |
| `web-ui/src/types/system.ts` | `FluencySettings` 接口 + `AppSettings.fluency?`（旧服务端可缺失） |
| `web-ui/src/components/SettingsPanel.vue` | 「AI 复查」段增 ⑤ 只读展示行（生效态 / 边际 / 回落端点 / env 口径） |
| `docs/DETECT_PIPELINE.md` | §5 契约枚举 + §7 ⑤ 事件条目 |
| `deploy/gateway/langfixer.env.example` | 打分端点注释改准 |
| `EVOLUTION.md` | 核查增补条目 |

## 三、自检记录

- `gec-core` 全量单测 337 过（新增 1 测）；
- `cargo check -p api-server` / `-p desktop-app` 过；
- `tools/fluency-prod/selfcheck.py` 全量 **PASS**（Qwen4-35B 网关现跑）：gray380 符号命中 89.3%（结论卡 89.1，+0.2pp）、纯查分定案 86.3%（结论卡 87.2，−0.9pp）；CSCDNS 1500 离线 89.0 / 86.4 逐位一致；
- web-ui `vue-tsc` 过；vitest 全量 187 过（新增 6 测）。

## 四、建议清单（结构性缺口，只列不扩工）

1. **逐错误 ⑤ 结论标注**：`Error` 增 fluency 复核元数据（verdict / Δ 摘要），错误卡片可标「经 fluency 复核采纳 / 重排」——需 wire 契约扩展。
2. **剔错汇总呈现**：响应带 ⑤ 报告摘要（`dropped` / `gray` / `ranked`），结果页给「N 条原文更顺已剔除」的可展开说明，而不是静默消失。
3. **⑤ 设置卡热改**：`enabled` / `margin` 进 `AppSettings` 持久化并让引擎热读（脱离「改 env + 重启」）；当前设置页只读。
4. **灰区复查结论呈现位**：⑤ 复查路由命中数在 ⑤ 节点副行 / 结果页单独说明（现混在 `source: llm` 错误里不可区分）。
5. **level 1 超时预算评估**：⑤ 逐错误打分串行发 LLM，长文本可能贴 60s 客户端超时线；考虑打分并发或按错误数上调超时。
6. **蒸馏表接入后再核**（EVOLUTION 阶段二遗留）：`TableScorer` 上线后 ⑤ 端点语义变化——表命中走查分、env 端点只对未命中 / 灰区生效，届时设置屏「生效端点」口径需同步。