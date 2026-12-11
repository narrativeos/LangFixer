# 外部校对服务接入与测评封装（Providers × 测评中心 × 测试集版本化）

状态：第一批已落地（测试集管理与制备：`datasets/registry/` 封存 + digest 门 +
版本门 + CI）；第二批已落地（接入端点管理：`gec-providers` crate + api-server
`/gec/providers*` 路由 + web-ui 进化中心「端点管理」页 N01–N04）；第三批已落地
（provider 臂接线：多臂同批串行 + 批次级冒烟锁 + 批内授权 / 缺口标注 /
污染标注 / 原始输出封存 + C03 矩阵）；第四批已落地（线上 source 归因看板：
`/gec/observability/sources` + 可观测 tab 归因面板，采纳归因挂来源/provider
身份）。流程验证：`.design-flow/eval-providers/`。
定位不变：本地、可定制规则、自学习；**云能力是可选层，不替代、也不被替代**
（NarrativeOS 规则 6）。本文合并三件事，它们共用同一套量具：

1. 方正校对 / 蜜度校对通等第三方校对服务的**接入**（provider 通道）；
2. provider 作为**参测臂**进测评中心，支持多 provider 横向比较；
3. **测试集封装与版本化**：每次测评显式锚定测试集版本，堵住 sig15 型事故复发。

## 1. Provider 连接器（接入面）

- 新 crate `gec-providers`，抽象一个 trait（对齐 `langfixer-llm` 包端点的做法）：

  ```rust
  trait ProofreadProvider {
      fn id(&self) -> &'static str;              // "midu" / "fangzheng"
      fn capabilities(&self) -> Vec<ScopeItem>;  // 校对项清单 ↔ docjob「校对项范围」参数
      async fn proofread(&self, text: &str, scope: &ProofreadScope)
          -> Result<Vec<ExternalIssue>, ProviderError>;
  }
  ```

- 每家一个 adapter：认证（API key 存本地设置，遵守 SECURITY.md）、限流、
  响应解析、**span 回原文对齐**（各家偏移/整句替换一律不信，diff 对齐后进打分口径）。
  adapter 内含**接口兼容层**：各家响应 schema、字段路径、偏移单位、整句替换 vs
  字级 diff 在此归一为 `ExternalIssue`；方正与自定义 REST 走此层，**蜜度已改专用
  adapter**（OAuth2 三段鉴权 + form 表单 + 嵌套 checklist，超出字段映射的描述能力，
  见 `PROVIDER_MIDU.md`）；此外可注册自定义字段映射（N02 登记、N03 样例句实调验证；
  存不下即 E6 拦截）。
- 类型映射：对方类型码 → `shared-model::error_types` v2（§11.11 分类法本就以校对通为
  参照系）；映射不上 `coarse_error_type` 回退，原类型码保留在元数据。
- 融合：与本地管线平级，`Error.source = "provider:<id>"`，与本地命中重叠时记入
  `also_found_by`（现成字段，零契约变更）。仅云端命中的建议默认**不进自动替换**，
  UI 展示「外部建议」徽标（同「LLM 兜底」模式）。
- 对象分两层（HELM deployment 的教训）：**provider 身份**（id、capabilities、类型映射表）
  与**端点实例**（base URL/认证/超时熔断/服务版本）——一身份可多实例（如内网网关）；
  双臂一致率挂实例；单实例身份臂名不变 `provider:<id>`，历史报告零迁移。
- 每 provider 独立 `CircuitBreaker` + 超时 + 结果缓存；缓存键拼入端点配置指纹，
  **新端点首跑禁用缓存**（防错误接入污染缓存），过 N03 探测门与冒烟后进正常通道；
  通道开关/版本进 `DetectParams` 指纹（`history_reusable` 才不会错误复用旧结果）。
- 隐私门：默认关闭；文档级/单次级显式授权；「只发灰区句」模式；`GEC_OFFLINE=1`
  一律不发。
- 候选 provider 池见 §8 目录；接入顺序按 E6 探测门与成本实测定。

## 2. Provider 即臂（测评面）

`eval_server.py` 已有「换臂 A/B」（`arm` 切注册表条目 → 同一基准 → 报告并排）。
扩展为 arm 轴新物种：

- arm 白名单加 `provider:<id>` 与 `fusion:local+<组合>`；复用 snapshot→PUT→restore
  与 RUN_LOCK；缓存/报告键天然含 arm，零改动。
- **打分口径不变、坐标系不变**（11-12 量具教训）：provider 原始输出经 adapter 对齐后
  进 score_f05 严格 (op, ref, span) 口径。run 产物**封存原始输出与对齐结果**——
  score_f05 是报告期的可复算视图，打分器修正只重打分、不回刷 provider（lm-eval
  `filter_list` / HELM `reeval`）。
- provider 臂新增指标列：
  | 指标 | 定义 |
  |---|---|
  | 增量召回 / 增量误报 | provider 命中且本地基线未命中的 gold 编辑 / 非 gold 命中 |
  | 融合臂 Fβ | 生产融合策略整链跑分（测「接进来之后」） |
  | 类型映射矩阵 | 对方类型 → v2 分类法映射率；按粗族分桶召回。并**宣称型数对照**三列：宣称型数（厂商宣传口径，仅登记不参与计分）/ 实检型码数（探测与 run 出参实际出现的类型码去重数）/ 映射率；宣称型数不等于能力，映射表未落码的型由 E6 拦下 |
  | 延迟 p50/p95 · 每万字成本 · 跳闸次数 | 黑盒服务保障 |
  | 双臂一致率 | 同句跑两遍，检测对方静默换版本 |
- **成本纪律（付费接口）**：同数据集 digest × 端点配置指纹已跑过时，P02 发起屏必须
  提示并默认给出**复用历史结果**；重跑需显式确认——缓存防重请求，报告层还要防重实调。
- 横向比较矩阵：行 = 臂（current / 各 provider / 各 fusion 策略），列 = 基准 +
  增量指标 + 成本。**融合策略本身也是臂**（quorum / 按域内采纳率加权）。
- 上线 gate：≥N 个基准增量为正且增量 FP 低于阈值才允许进生产。
- 线上持续评测：adopted/rejected 按 `source` 归因，per-provider 采纳率是滚动真值；
  基准测评定「接不接」，线上归因定「留不留、权重多少」。

## 3. 测试集封装与版本化（量具的地基）

现状三连问题：gold 文件无版本、报告键无指纹、**`cache_path` 不含 gold 内容**
（gold 被替换后旧缓存照命中——sig15「历史数字作废」事故的机制根因）。

- `datasets/registry/<name>.<vN>.json` manifest（封存物）：

  ```json
  {
    "name": "sig15", "version": "v2", "supersedes": "v1",
    "digest": "sha256:…",
    "n_sentences": 1000, "n_gold_sentences": 542, "n_gold_edits": 792,
    "lang": "zh", "beta": 1.0, "splits": ["sig15"],
    "provenance": {"source": "yacsc 修订版", "builder": "make_gold.py", "built": "…"},
    "decon_blocklist": "blocklist_v7",
    "sentence_ids": "stable@sig15",
    "arms_banned": [],
    "provider_contamination": "possible",
    "notes": "v1 含标注噪声，历史报告已标记作废"
  }
  ```

- 内容寻址：digest 是版本真身，`vN` 只是别名；`load_gold` 先校验 digest，不符即拒跑。
- gold 带**逐句稳定 id**（内容哈希，重排/重铸不变）：supersedes 链 vN→vN+1 给出句级
  diff（新增/修订/删除了哪些句），R03 校验屏直接带 diff 预览。
- 每次 `POST /eval/run` 显式带 `version`（缺省 = registry 当前版），报告 `config`
  必写实际 version + digest + n_gold_edits + **scorer/pipeline commit 指纹**；
  **缓存键拼入 digest 短哈希与端点配置指纹**。
- 版本门：diff 视图 / contributions 聚合前比对各报告 gold 指纹，跨版本拒并排（标红）；
  被 supersedes 的旧版报告自动挂 `superseded_by` 徽标。
- manifest 编码既有纪律：`arms_banned`（v23 不得作 Qwen3.8 系评测集）由量具执法；
  `provider_contamination` 按**数据集版本**绑定（midu 初赛伪数据 vs midu_gold 人工修正版
  风险不同），并关联去污染块表版本。
- 送检（厂商曝光）台账走侧表 `registry/<name>.<vN>.exposure.json`（append-only，与句 id
  侧表同族；manifest 封存物不可追加故不入 manifest）：盲测料送检即对厂商完全曝光，
  用一轮永不复用打分；`registry_tool.py expose --name X --vendor V --batch roundN` 登记
  （同 vendor+batch 重登拒），`list` 总览出「送检过」列防无意识复送。
- 发版 = 新 manifest + supersedes 链，旧版永不删；CI 校验 registry 引用文件 digest
  全部对得上（对齐 `tools/check-*.mjs` 家族）。

## 4. 流程画布（design-flow）

功能名 `eval-providers`，五条泳道（**测试集管理与制备为第一泳道**）：

- **测试集管理与制备（第一批）**：R01 registry 列表 → R02 制备配置（源语料登记 +
  builder 固定种子 + supersedes + changelog + 污染声明 + 逐句稳定 id）→ R03 构建与
  校验三门（digest 重算可复现 / 去污染块表 / 当前臂冒烟打分，输出 supersedes 句级
  diff 预览）→ R04 发布确认·封存；
- **接入端点管理（第二批）**：N01 端点列表（身份 › 实例两层）→ N02 添加端点（先选
  身份 → 接入配置 → **接口兼容层**）→ N03 探测 + 类型映射门（含新端点首跑禁缓存
  纪律）→ N04 详情·摘除引用检查；
- **发起测评**：P01 配置（基准@版本、臂**多选/全选**、mode、**批次级冒烟策略**，
  发起即锁）→ P02 确认（manifest 摘要 + 量具 commit 指纹；**多臂逐臂确认卡**：
  通道/成本预估/**数据集×端点重复实调提示，默认复用、重跑需显式勾选**；批内首个实调批准后，后续组合标「已批准」直接继续）→
  P03 运行（批内逐臂串行，原始输出封存）→ P04 报告；
- **横向比较**：C01 报告列表 → C02 并排对比（同 gold 门）→ C03 provider 对比矩阵；
- **错误与拒绝**：E1 digest 不符（制备/加载双入口）/ E2 arms_banned / E3 provider
  跳闸 / E4 并发锁（排队期间锁版）/ E5 跨版本比较拒绝 / E6 探测失败·类型不可映射。

## 5. 代码触点与落地顺序

**第一批 = 测试集管理与制备**（量具的地基先行：没有封存物，provider 臂与
版本门都无从谈起）：

| 步 | 触点 | 说明 |
|---|---|---|
| 1 | `datasets/registry/` + manifest 发版链 | 制备配置（源登记 + builder 固定种子）→ 三门校验（digest / 去污染 / 冒烟）→ 封存；`make_gold.py`/`prepare_ctc.py` 改产 manifest + 逐句稳定 id（supersedes 句级 diff） |
| 2 | `datasets/eval_server.py` | `load_gold` digest 断言；`cache_path` 拼指纹（gold digest + 端点指纹）；run/reports 透传版本与量具 commit；封存原始输出 —— 堵 sig15 型事故 |
| 3 | 版本门 + `arms_banned` 执法 + CI | run/reports/diff 三处；`tools/check-registry-digests.mjs` |

后续批次：

| 步 | 触点 | 说明 |
|---|---|---|
| 4 | `gec-providers` + 一个 adapter | 蜜度先通（分类法已对齐校对通）；身份/实例两层；新端点首跑禁缓存 —— **第二批已落地**：crate + 探测门禁（probe→gate_passed）+ 端点 CRUD + 上下线/删除引用检查 + web-ui N01–N04 |
| 5 | provider 臂 + 增量指标列 | eval_server + api-server `routes/eval.rs` 透传 —— **第三批已落地**：eval_server 臂解析 `provider:<identity>[@实例]`（E2 双形态执法 / E3 缺口句标注 / 端点指纹缓存键 / 原始输出封存）+ 批次级冒烟锁（`datasets/.eval_smoke_batches.json`）；api-server `/gec/providers/call` 实调路由；web-ui 多臂同批串行 + 实调授权 + 报告/C03 矩阵透传 |
| 6 | 横向矩阵 + 线上 source 归因看板 | web-ui 进化中心 —— **第四批已落地**：C03 矩阵（第三批随交付）+ source 归因看板：`GET /gec/observability/sources?lang=`（反馈日志按来源聚合，provider:<身份>[@实例] 坍缩到身份 =「采纳归因挂身份」）+ 可观测 tab「线上 source 归因」面板 |

流程批准后再动代码。

## 6. 外部测评框架调研结论（GitHub，2026-11）

调研对象：lm-evaluation-harness、HELM、Inspect AI（UK AISI）、OpenCompass、
promptfoo、LangSmith。总判断：**manifest 封存 + provider 即臂 + 版本门**的三件套与
主流设计同构，且比多数框架更严（它们多靠 git/约定，缺跨版本并排拒绝这类硬门）。
可直接吸收四点：

| # | 出处 | 机制 | 落点 |
|---|---|---|---|
| 1 | lm-eval-harness | task 配置自带 `metadata.version`；「配置 + 代码 commit hash」才是复现单位 | 报告 `config` 现记 gold version+digest+n_gold_edits，**补 scorer/pipeline commit 指纹**——量具自身的版本 |
| 2 | lm-eval `filter_list` / HELM `reeval` | run 存原始输出，打分是报告期的可复算视图，一次 run 可出多个命名列视图 | run 产物封存 provider/管线原始输出与对齐结果；score_f05 成为视图之一。打分口径本身不变（坐标系纪律保留），但**打分器修正不必回刷 provider**（黑盒调用贵，这条是省成本关键） |
| 3 | HELM model metadata 与 model deployment 分离 | 模型「身份」与「接入实现」两层；一个模型可挂多个 deployment | N 泳道端点对象拆两层：provider 身份（capabilities、类型映射表）与 endpoint 实例（base_url/认证/服务版本）；同一服务可注册多端点，双臂一致率挂在 endpoint 上 |
| 4 | HELM 新模型流程 | 新接入模型建议 `--disable-cache` + 小样本先跑，防错误连接污染缓存 | N03 探测门补一条：端点**首跑禁用缓存**（或缓存键拼入端点配置指纹），通过冒烟后才进正常缓存通道 |

次要印证（现有设计已对齐，无需改）：Inspect 的种子化 shuffle ↔ builder 固定种子；
OpenCompass 的 registry + `work_dir` 输出独立目录 + summarizer 展示层 ↔ 我们的报告目录与
横向矩阵；promptfoo 自定义 provider 的最小 adapter 契约 ↔ `ProofreadProvider`；
LangSmith「线上失败 trace 沉淀为新版本数据集」↔ source 归因 + 蒸馏回路；
lm-eval 把去污染写成 task 字段 ↔ manifest 的 `decon_blocklist`。

以上四条与逐句稳定 id 建议已于 2026-11-30 并入 §1–§5 正文与画布，不再单列。

### 6.1 补充调研（第二批收口，2026-11-30）

第二轮为设计文档深读 + 仓库检索：lm-eval-harness `docs/task_guide.md`、
OpenCompass 仓库、promptfoo `docs/providers/`、LangSmith `evaluation/concepts`；
检索「evaluation harness」「LLM benchmark framework」「中文校对」「校对 并行测试」。

| 出处 | 机制细节 | 对本设计的判定 |
|---|---|---|
| lm-eval task_guide | task YAML 顶层自带 `version`（默认 1.0）；一个 task 可挂多条 `filter_list` 处理链，一次 run 产出多个命名打分视图；请求缓存键含 task 配置 | 与 #2 同构（原始输出封存、打分是报告期视图）；缓存键必须拼配置指纹，否则配置变更误命中旧缓存——即 §1 端点配置指纹的业界依据 |
| lm-eval group 配置 | 多 filter pipeline 一次声明、按 run 复用，原始输出只产一次 | 印证「run 一份、视图多份」；「一批内逐臂串行、样本输出共享」是业界常态，对应 P03 批内逐臂串行 |
| OpenCompass | 数据集与模型两个注册表，评测任务 = 数据集×模型组合；输出进 `work_dir` 独立目录；闭源端点走 model api 注册 | 与 §2 横向矩阵、报告目录结构同构；注册表两层 ↔ 身份›实例 |
| promptfoo providers | provider = 最小 adapter 契约（`id` + `callApi`），配置带 label 即可参与横向比较；结果缓存**默认开启**、可关 | `ProofreadProvider` 契约一致；「默认开缓存」恰是 §1「新端点首跑禁缓存」要防的反面教训 |
| LangSmith concepts | 数据集自带版本（不可变快照），实验显式锚定 dataset+version；离线评测与线上评测是闭环两级，线上失败样本沉淀为新数据集版本 | 与 §3 manifest+版本门同构；source 归因+蒸馏回路有业界先例 |
| 生态检索 | 「中文校对」检索结果多为无关噪声；「校对 并行测试」零结果——**第三方审校服务横向实测评测无现成开源项目** | §8 目录「发展方向」承认缺统一衡量口径与实测验证，开源界同样空白：增量召回/增量 FP 门+版本门是补位而非重复造轮子 |

第二轮不新增机制改动，只补两条印证（缓存键拼端点配置指纹；本领域无开源先例
的定位判断）与 §8 目录缺口的互相印证。§7 决策记录四项（冒烟批次级开关、跳闸
继续+缺口标注、两层端点形态、重复实调提示+批内「已批准」）均已在 §1–§4 正文与
画布落定。

## 7. 决策记录（2026-11-30）

| 决策 | 结论 |
|---|---|
| 冒烟门 | **批次级可配置开关**：冒烟先行（默认）/ 仅冒烟 / 直接全量；发起即锁，同批不改，改策略 = 另开新批次 |
| E3 provider 跳闸 | 本次 run **继续**，报告带缺口标注（不 abort） |
| 端点形态 | provider 身份 › 实例两层确认；多实例臂 = `provider:<身份>@<实例短名>`，单实例不变 |
| 第三方重复实调 | 数据集 digest × 端点配置指纹一致即提示，默认复用历史结果，重跑需显式确认 |
| 第三方批内授权 | 向外部端点发送数据 = 批次级授权：批内**首个**数据集×端点实调需显式批准；批准后同批后续组合显示「已批准」直接继续，不再逐句拦截 |

## 8. 候选 provider 目录

来源：《2026年度出版业审校服务软件推荐目录与说明》（出版单位联合体交流评议材料，
非采购依据；六家排名不分先后）。作为 `gec-providers` 的候选池：端点按需注册，
能否上线由 E6 探测 + 类型映射门与成本实测决定。

| 产品（版本） | 单位 | 备注 |
|---|---|---|
| 方正智能辅助审校系统 V7.0 | 北京北大方正电子 | 30+ 出版垂类、语料体系较全；已在接入计划（fangzheng adapter） |
| 聚典智能审校系统 V2.0 | 上海辞书出版社 | 知识审校/释义/术语一致性积淀深；有公开查询 API 先例，adapter 可先行 |
| 首阳文正 AI 出版协作平台 V4.0 | 陕西师范大学出版总社 | 专著/教材场景匹配度好；平台型形态，API 可得性待探 |
| 「版慎通」智能审校系统 V1.6 | 江西朗知中文数智 | 轻量化部署、「解析结构化/推理可循环/核验有依据」；适合灰区句通道试水 |
| 大脑审校 V7.0.2.6149 | 山东出版数字融合产业研究院 | 基础审校 + 文档格式规范化；工程稳定性是卖点 |
| 前方捷盾新闻出版智能审校服务 V1.0 | 杭州前方信息技术 | 「AI+人工」双重检校闭环、集成多家软件——**服务型**，宜作人工评测基线参照，不是纯 API 臂 |
| 蜜度校对通 | 蜜度 | 不在本次出版目录（社媒/政务新媒体场景），adapter 已列入接入第一步 |
| QKCLAW 科技期刊智能审校系统 | 单位待查 | 不在本次出版目录；**无公开 API**，走 §9 文件臂。免登录样张解析可行性已验证（§9.3）；站点 `llms-full.txt` 白皮书作缺口标注材料 |

目录「发展方向」两点与本设计直接呼应：其对「误报控制缺少统一衡量口径」「选型引入
概念验证/实测」的缺口，正是本测评中心的增量召回/增量 FP 门与 PoC 式批次测评要回答的。

## 9. 离线测评模式（文件臂）

面向不提供 API 的审校产品（首个实例：QKCLAW——网页上传 .docx/.doc/PDF，交付带
Word 修订与批注的批注版 .docx）。一条臂不走 HTTP，改走「导出—交付—回收—解析」
四步；回收物即该臂的原始输出，之后与在线臂同管道、同报告。

**A/B 场景口径**（2026-12 前端 `vendor-eval-scenarios` 定版）：§1–§2 的 provider
连接器与实调臂即**场景 A（厂商给 API）**——登记端点、E6 探测、
`provider:<身份>[@实例]` 逐句实调（报告附端点延迟摘要）；本节四步即**场景 B（厂商
只收文件）**——零实调，回收物即原始输出（报告附回收质量指标）。判定口诀「能不能
逐句调用」；测评中心「厂商评测」tab 的 V00 场景选择屏即按此分叉，两场景报告同管道、
同表可比。

### 9.1 四步流程

1. **任务包导出**：语料经 `load_gold`（manifest + digest 断言照跑）打包为
   `.docx`（每样本一段、带样本 id 锚点）+ `task_manifest.json`
   （benchmark@version、digest、导出时间、任务包指纹）。导出时同步落盘
   **offset ↔ docx 位置映射表**（样本 id → docx 段落/字符区间），封存进 run
   目录——回收后还原 span 的唯一依据。一个批次一个任务包；发起即锁，同批不改
   （同 §7 冒烟门与授权门的口径）。
2. **交付台账**：run 目录记 `dispatch.json`（厂商、交付物文件名 digest、交付/
   回收时间）。厂商交付物**原样封存**进 run 目录，禁缓存改写。
3. **回收解析**：每厂商一个解析器，把交付物提取成统一 Proposal 流——Word 修订
   `w:ins`/`w:del` + 批注 → span + explanation；署名/分组 → type_map（QKCLAW 的
   4 类审阅者署名即 4 组映射）；直接给 JSON 的厂商走更简解析器。位置还原用 1.
   的映射表 + 原文文本对齐，对不上**降级段落级**并在 span 精度门如实标注。
4. **汇总报告**：span 级 P/R/F1 照现有管道跑，离线臂与在线臂同表可比；另出
   **任务级检查清单**（统计矛盾、撤稿文献、中英摘要数值对照等——此类卖点不在
   span 口径内，单列检查项通过率）。

### 9.2 门与边界

- 解析产物落现有 `cache_path` 体系，缓存键拼**解析器版本指纹**（解析器变更 =
  端点变更，同「新端点首跑禁缓存」规则）。
- E6 门替代口径：免登录样张解析通过 + golden set 试跑，替代 HTTP probe；
  不进在线 provider 通道（无 endpoint，依赖监督显示 off 不报红）。
- golden set 送厂 = 数据泄露面：`provider_contamination` 字段照记；厂商稿件
  留存策略未确认前不得直接送 golden set，先用免登录样张/公开语料开发解析器。
- 定位同前方捷盾「服务型人工基线参照」，但半自动：人只做批量上传/回收，
  解析与打分不进人工。

### 9.3 样张验证（2026-11-30，免登录样张实测）

免登录直链（`llms-full.txt` 末节列全）：`https://qkclaw.com/samples/` 下
`sample-edit-{zh,en}.docx`、`sample-precheck-{zh,en}.docx`、
`sample-issue-{zh,en}.docx`。解包修订稿两份 + 整期清单一份实测：

- 4 类审阅者分组直接落在 `w:author` 属性（修订与批注皆有）：中文版
  「编辑助手-字词与语病 / 格式标点数字 / 参考文献 / 待作者核实」，英文版
  「QKCLAW-Language / Format & Punct / References / Author Query」——
  type_map 即作者串匹配，无需启发式。
- 批注正文 = 【类型】+ 理由，`commentReference` 锚点齐全（抽查 6/6）
  → explanation 直接可用。
- 修订：替换 = 同作者成对 `w:del` + `w:ins`，纯删 = 单独 `w:del`，可提取。
- **格式修订在 `rPrChange` 而非 ins/del**——解析器必须覆盖，否则「按类一键
  接受格式修订」那部分卖点会漏统；其位置同样在 run 内文本流上，映射表照用。
- 整期清单 docx 为表格体（序号/页码/类型/文章/原文/建议修改/确定疑），
  直接读入任务级检查清单；「确定/疑似」二档可作置信度列。

据此 E6 替代门的前半（样张解析通过）已达成；后半（golden set 试跑）待厂商
稿件留存策略确认后再跑。

### 9.4 落地与端到端验证（2026-11-30）

- 代码触点：`datasets/offline_arm.py`（任务包导出/交付物解析/对齐，纯标准库；
  `PARSER_VERSION` 入缓存指纹）；`datasets/eval_server.py` 新增
  `/eval/offline/export`｜`/eval/offline/ingest`｜`/eval/offline/runs` 与臂
  `file:<vendor>`（回收后走与在线臂同一打分/报告管道；缺样本 = 缺口 run 继续）；
  api-server 代理 `/gec/eval/offline/*`。台账 `datasets/.eval_offline_runs.json`；
  交付物原样封存在 `eval_reports/offline/<orun_id>/`。任务包下载走
  `GET /eval/offline/package/:orun_id`（FileResponse + api-server `forward_file`
  字节透传 + 桌面端 base64，2026-12 补；台账行「下载任务包」按钮）。
- 坐标系：解析器产**字符**坐标；ingest 落缓存时统一换算 **UTF-8 字节**坐标
  （与生产 gold/生产侧 span 同口径，蜜度 adapter 同源）。
- E1/E2 同类门在 ingest 落地：gold 已发新版（digest 不符）拒回收（force 除外）；
  同数据集@digest 已回收再导出 = 已跑过提醒（confirm 除外，P01 口径）。
- 端到端：sig13 导出 1000 句 → 用 gold 编辑合成交付物（1456 处修订）→
  ingest（窗口 1000/1000，降级 0，未归属 0）→ `arm=file:qkclaw` 打分：
  严格 P/R/F0.5 = 1.0/1.0/1.0，缺口 0。真实样张（免登录 zh/en 两份）解析
  结果见 §9.3；样张里「署名即 w:author、批注理由重叠即挂」在代码路径中同样成立。
- 回收侧上传 UI（测评中心 → 「离线臂（文件臂）」区）：导出任务包直接取
  当前基准/子集，已回收再导出弹「已跑过」提醒，需勾「重发=新批」才发 confirm；
  回收支持选厂商回传 .docx（base64 走 JSON body 过各层转发代理，ingest 入口
  `artifact_base64`；api-server 该路由体上限提到 32MB），台账列出每任务包的
  已回收厂商（提案/降级/无署名）与一键「跑 file:<vendor>」（离线臂零实调，
  冒烟策略直接 full）。桌面端同名 Tauri 命令 offline_export/offline_ingest/offline_runs。
