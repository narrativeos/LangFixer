# 蜜度（校对通 / 铀媒）adapter 接入说明

对应实现：`gec-providers/src/midu.rs`（`MiduAdapter`）、`gec-providers/src/config.rs`
（`midu_identity()` 身份模板）、`gec-providers/src/runtime.rs`（按身份 kind 选 adapter）。
通用外部端点口径见 `EVAL_PROVIDERS.md`（本文只写蜜度一家的差异与待办，不重复其决策记录）。

## 1. 契约来源与时效

- 《智能校对和内容安全管理 Api 接口说明文档》，上海蜜度信息技术有限公司，对外 API 版；
  本地留档 `CSR-文本检测/智能校对和内容安全管理Api接口技术文档.docx`（材料集为 2022 年版本）。
- 旁证：`蜜度校对通文本检测报价表(含套餐,api).xlsx`（确认 API 版对外销售）、
  网页版 `jdt.midu.com/text`。
- **时效声明**：本文口径取自上述 2022 版文档，未与厂商当前版本核对。真正下单前以
  商务提供的最新接口文档为准；字段与地址若有出入，按 §5 的探测流程校准即可，
  业务代码只需改 `midu.rs` 内的路径常量与解析函数。

## 2. 与通用 REST adapter 的三处硬差异

`RestAdapter` 是 `Authorization: Bearer` + JSON body 形态，蜜度**不吃这套**，故单独成模块：

| 维度 | 蜜度契约 | 代码位置 |
| --- | --- | --- |
| 鉴权 | OAuth2 三段式：`authorize` 换授权码（10 分钟有效）→ `token` 换 `accessToken` → 业务调用；厂商明示**不支持 refreshToken** | `MiduAdapter::fetch_token()` |
| 请求体 | `application/x-www-form-urlencoded`；`accessToken` 是**表单字段**而非 header | `MiduAdapter::call_correct()` |
| 成功判定 | HTTP 恒 200，成败看响应体 `code`（oauth 段 `"0000"`、校对段 `"200"`；文档示例里数字与字符串两种写法都出现，故按串比对） | `code_str()` / `CORRECT_OK` |

补充口径：

- **token 过期**：业务码 `30004` → 丢弃缓存 token，重走 authorize+token 后**重试一次**；
  再失败即 `ProviderError::Auth`。
- **token 有效期**：响应字段 `expireIn` 的文档说明写作「默认 24 小时」，但示例值
  `1541143120683` 是**绝对 epoch 毫秒**时间戳。实现按「大于 `1e12` 当绝对时刻，
  否则当相对时长」处理（`expire_at_ms()`，有单元测试钉住），并在到期前 60 秒主动重取。
- **定位坐标系**：`position` / `length` 按 **UTF-16 code unit** 计（厂商是 JS 侧口径）。
  纯中文（BMP）时与字符数相同，emoji / 生僻字是代理对会整体错位，故按 code unit
  建表再换字节，并在切片前吸附到字符边界（`utf16_span_to_bytes()`）。
- **原文为准**：`src` 一律按 span 从送校原文切片，不信回显 `word`。
- **纠错动作**：`action.id` 1 标记 → 建议等于原文（不改写）；2 替换 → `suggest[0]`；
  4 删除 → 空串（与 `ExternalIssue.reference` 的「空串 = 建议删除」口径一致）。

## 3. 能力值与类型映射

蜜度的能力项（响应侧 `type.belongId`）里只有**文字标点差错**一类能落进 LangFixer zh
分类法。时政敏感、知识校验、自定义词诸项**不属 GEC 分类法**，因此：

- 送检时 `ability_ids` 固定为 `GEC_ABILITY_IDS = [9, 31, 32, 35, 34, 39, 36, 20, 21]`；
- 上游若仍返回未送检能力的条目 → **跳过并计数**（`skipped_out_of_scope()` + WARN 日志），
  不会把它们塞进未映射清单去卡 E6 门。**分类法口径不因外部端点放宽**
  （`EVAL_PROVIDERS.md` §7）。

| belongId | 蜜度能力名 | LangFixer error_type | 默认送检 | 备注 |
| --- | --- | --- | --- | --- |
| 9 | 错别字、词 | `spelling` | 是 | |
| 31 | 多字错误 | `extra_char` | 是 | |
| 32 | 少字错误 | `missing_char` | 是 | |
| 35 | 语义重复 | `semantic_dup` | 是 | |
| 34 | 语序错误 | `word_order` | 是 | zh 无独立常量，取分类法里的 `word_order`（ja 常量、语义同名） |
| 39 | 量和单位差错 | `quantity_unit` | 是 | |
| 36 | 数字差错 | `numeral` | 是 | |
| 20 | 句式杂糅 | `blend` | 是 | |
| 21 | 标点符号差错 | `punctuation` | 是 | |
| 24 | 句子查重 | `redundant_component` | **否** | 对应关系为**推测**，待实调校准 |
| 23 | 英文校对 | `grammar` | **否** | 对应关系为**推测**，待实调校准 |
| 8 / 122 / 105–118 / 2001–2007 等 | 时政重点词、媒体禁用慎用词、涉政敏感系、自定义词系 | — | **否** | 不属 GEC 分类法，永不送检 |
| 119 / 101 / 123 / 19 / 124 / 240 / 6 | 重要讲话引用、姓名职务、地理、机构、专名术语、法规名、常识差错 | — | **否** | 知识校验系，需事实库而非 GEC |

`midu_identity().type_map` 以上表为 seed，N02 表单可增改；E6 门要求探测命中的类型码
**全部** exact 或 canonical 命中，未映射即不可上线。

## 4. 端点配置（N02）

| 字段 | 蜜度填法 |
| --- | --- |
| 身份 | `midu`（内置模板已带 type_map 与 base URL 预填） |
| `base_url` | API 根 `https://api-open-wx-www.yqt365.com`（粘成整条 `…/article_correct_external` 也会被截回根，`resolve_root()`） |
| `app_id` | 商务分配的 **appId**（非密钥，GET 侧直出、可回显） |
| `api_key` | 商务分配的 **appSecret**（仅本地 settings JSON；GET 侧只回 `has_key`） |
| `compat` | 留空（蜜度不走兼容层） |
| `request_text_field` / `request_scope_field` | 对蜜度无效（协议固定 `text`，不接受范围参数） |
| 校对项范围勾选 | 对蜜度无效：送检项由 `GEC_ABILITY_IDS` 固定，以免未经实调的「勾选→能力值」对应关系静默丢能力 |

`app_id` 参与配置指纹（`endpoint_fingerprint()`）：换 appId = 换一份商务开通，
熔断器重建、`gate_passed` 失效。

## 5. 上线步骤（N02 → N03 → 上线）

1. 商务拿到 appId / appSecret（接口版需商务洽谈，见报价表；文档本身不含申请流程）。
2. N02 填身份 `midu` + base URL + appId + appSecret，保存。
3. N03 用**含典型差错**的样例句实调探测：期望 `ok = true`、映射覆盖全部 exact、
   `can_go_live = true`，探测通过即持久化 `gate_passed`。
4. 上线（`enabled`）。此后测评 provider 臂与生产渠道走同一条 `proofread` 路径
   （缓存门 + 熔断门照旧）。

## 6. 已知表现与演练

- **无凭据 / 凭据错**：探测在鉴权阶段就失败，`probe.error` 里带 `appId` 字样，
  `can_go_live = false`。**这是预期表现**，不是接线故障：`authorize` / `token`
  阶段的非成功码按**配置错误**处理（`ProviderError::Auth`，不计生产熔断失败），
  所以拿不到 appId 时蜜度端点不可能过 E6 门。
- **未接的接口**（本批明确不做，未来按需再接）：
  3.0 `get_correct_ability`（能力目录，可用来自动核对上表）、
  3.2 `get_wbjc_auth_info`（剩余字数额度，可做配额预警）、
  4.1–4.5 自定义词增删改查、4.6–4.9 领导人数据、5.1–5.6 领导人排序 / 区村镇 / 机构职务。
- **无凭据时怎么验证代码**：跑 `cargo test -p gec-providers`。`midu.rs` 的测试用
  axum 起了一个按真实契约形状搭的 mock（oauth 两段 + 校对接口），覆盖 token 两步流、
  表单字段与文本往返、UTF-16 定位（含代理对）、`30004` 过期重取并重试一次、
  过期时刻主动重取、业务码错误映射、未送检能力跳过并计数、以及走真实
  `EndpointRuntime::probe` 的 E6 可上线判定。真实账号到手后只需把凭据填进 N02，
  同一条链路真机复跑。

## 7. 待实调校准清单

1. `belongId` 24（句子查重）、23（英文校对）→ 分类法对应为推测；默认不送检。
2. `action.id` 是否还有其他取值（文档只列 1/2/4）。
3. `position` 在含代理对文本上的真实口径（现按 UTF-16 code unit 处理并有边界吸附）。
4. 校对接口成功码是否只回 `"200"`（现同时接受 `"0000"`，见 `CORRECT_OK`）。
5. `ability_ids` 与勾选范围的对应关系、以及 3.0 能力目录返回的 id 与本文表是否一致。
