# site-patrol —— 授权站群定向巡检

ROADMAP 轨道 G 的最小闭环实现。给用户做**定向站点监测**的产品能力，同时为
cec-corpus 盲测评测集供给原料。边界如下，改动前必读。

## 项目边界

- **只巡检登记站点**：`patrol/sites.json` 中 `authorized=true` 的站才抓取。
  不做通用爬虫、不做站内搜索、不做全量爬。
- **仓内零正文**：`results/`、`state/`、`reports/` 只存
  url / 页面 sha（fnv64）/ 错误签名（`type|rule_id|归一original`）/ 摘要。
  页面正文只在 `export` 时按需重抓，导出目录 `patrol/export/` 已 gitignore，
  绝不进这个开源仓。
- **盲测用途**：导出产物是评测集原料（经 cec-corpus 门 + 脱敏后入库），
  **不进训练语料**。盲测集 ≠ 训练语料。
- 快筛复用 `gec-zh` 规则引擎（`rules::detect_local` + 词表 `lexicons/`），
  与产品引擎同源，规则只写一遍。

## 数据布局

```
patrol/
  sites.json          # 站点登记表
  state/<domain>.json # 页面 sha + sig 集 + resolved 集（差分基线）
  results/<runid>.jsonl # 每轮新增 sig（url/type/rule_id/original 截断）
  reports/<runid>.md    # 每轮差分报告
  jobs.json           # 面板任务表（gitignore）；.run.lock 串行锁（gitignore）
  export/             # export 产物（gitignore）
```

所有路径相对工作目录的 `patrol/`；部署时用 `LANGFIXER_PATROL_ROOT` 钉死
（CLI 与 api-server 同口径），`run` 遇空站点表会拒跑而非空转。

## 用法

```sh
# 登记（TRS 站形：/柱/index.html + /柱/index_{p}.html，文章 /p/N.html）
cargo run -p site-patrol -- add --domain www.cfemg.cn --shape trs_index \
  --columns jtxw,cjxw,xyzx --scheme http --authorized --note "公开官网自证7"

# 巡检一轮（首轮建基线；再跑看 新增/遗留/修复/回归 差分）
cargo run -p site-patrol -- run --domain www.cfemg.cn

# 摘要
cargo run -p site-patrol -- report

# 导出正文交 cec-corpus（由 cec-corpus tools/ingest_export.py 过门+脱敏）
cargo run -p site-patrol -- export --domain www.cfemg.cn \
  --out ../cec-corpus/inbox/langfixer/<YYYY-MM-DD>

# 登记判形（只取首页，trs 判形必要时再取 1 栏目页；输出登记候选 JSON，不落正文）
cargo run -p site-patrol -- probe --domain www.cmpbook.com

# 逐页现场重抓 + 整改建议 JSON（管理台「处理建议」同源；正文只在内存
# 中流转不落盘，供人工确认后交站点方修正）
cargo run -p site-patrol -- page --url https://www.example.com/p/1.html --json
```

- `shape`：`trs_index`（TRS 柱目分页）| `id_sweep`（`--url-template` 含
  `{id}` + `--id-range a,b`）| `link_seed`（`--seeds` 列表页绝对 URL 逗号串，
  抽一跳 `article_re` 匹配的链接；query 分页站/MVC 站通用）。
- 登记与巡检发起都可走管理台「站点巡检」面板：「添加站点」**只需填域名**，
  形态、栏目/种子、正文正则由后台 spawn `probe` 自动判形适配（只取首页
  +必要时 1 个栏目页，属登记适配而非巡检监控；不满意可展开「高级」手动
  指定，显式字段永远优先于探测；查重把 www 前缀视作同一站，裸域名探测
  不通时会提示改填 www 版）；站点表「巡检」后台发起一轮快检、「深度
  巡检」发起一轮完整审校（POST `/patrol/run`，`deep` 字段区分，面板实时
  展日志、可终止；任务表落 `patrol/jobs.json`
  （gitignore），重启后面板历史不丢，重启时在途任务标「服务重启中断」，
  巡检结果照常落 `patrol/` 文件）；写面与设置写入同一授权口径。
  明细表的逐页「处理建议」也走面板（GET `/patrol/page-issues`，现场重抓
  不落盘，见下节）；导出仍只走下面的 CLI。
- **定时巡检**：设 `LANGFIXER_PATROL_EVERY_MIN=<分钟>` 后 api-server 自动
  按周期串行巡检全部授权站（未设=不启，仅面板手动）；与面板/手跑同受
  `patrol/.run.lock` 串行保护，不会互相踩 state。
- `run` 默认实时逐页打日志（`[n/total] url → 复用/新筛/壳页/失败`），
  调试时便于盯过仓过程；不要日志加 `--quiet`。
- 抓取串行 + 300ms 间隔（**失败也限速**，死站不连击）；https 失败自动降级
  http（未显式 `--scheme` 时）；默认带 LangFixerPatrol UA（`--ua` 可覆盖）；
  重定向落点跳出登记域/子域的页**不计内容**（防站外正文记在授权域 sig 下）。
- 页 sha 未变则复用上次 sig（不重筛）；死页签名（「没有办法找到」等）与
  <120 字壳页自动跳过；非 UTF-8 页按 BOM/meta 嗅探解码，无声明时 GB18030
  兑底；仍解不出的计失败并进报告 URL 清单。
- 死页 404 从严：正文里单独出现数字 404（如「404 页报告」）不判死页，
  只有固定语境（「404 Not Found/错误/出错」「页面…404」「错误码:404」）
  才算；≥400 字正文一律不判。
- 差分口径：`新增`= 上次 state 没有的 sig；`遗留`= 两边都有；
  `修复`= 同页上次有本次无（入 resolved 集）；`回归`= resolved 再次出现；
  上轮有本轮枚举不到的页只报「改版/下线」，不判修复。
- sig 口径：`type|rule|归一前60字|fnv64全文指纹`。前 60 字相同、后缀不同
  的两条错误靠指纹分开，不再同串漏报。旧格式 state 升版后首轮为迁移轮：
  新增/回归判定双口径对齐（旧串命中也算遗留），差分遇「仅多指纹段」的
  同名旧串不当「已修复」入表，报告尾部注「sig 口径迁移轮」；此后旧串随
  各页 sha 变动逐步自然换代，旧串不会残留在 resolved 里引发误报回归。

## 深度检查模式（`--deep`）

默认巡检是本地规则快筛（`detect_local`，零外部调用）。预算允许时可升级为
**深度检查**：把每页正文 POST 给服务端 `POST /gec/detect`（固定 `level: 2`，
即产品页「标准检查」档；缺省 level=1 下 L3 与灰区复查的门控不触发，等于
零 LLM 调用）走完整审校管线（规则→L3 特征→决策→LLM 灰区句定向复查），
和用户在产品页
粘贴一段文字得到的是同一套能力；抓取、去重、sha 复用、差分记账不变。

- **发起**：面板站点行「深度巡检」按钮（行内二次确认，避免误点烧预算）；
  CLI `run --deep`。定时调度永远走快检——自动轮不得静默产生 LLM 费用。
- **前提**：跑 site-patrol 的进程要能访问服务端 detect 入口并持管理凭证：
  `LANGFIXER_ADMIN_TOKEN` 必需（缺失整轮拒跑并报错，不逐页超时）；入口地址
  取 `GEC_PATROL_DETECT_URL` 优先，缺省由 `LANGFIXER_BIND`/`PORT` 拼
  `http://{bind}/gec/detect`（生产容器网绑定直接可用）。用超管凭证是为
  不占用户配额；token 会短暂出现在 curl 进程参数里，仅在单机 root 部署面
  前暴露，多租户机上请改用独立低权凭证并显式 `GEC_PATROL_DETECT_URL`。
- **成本与耗时口径**：费用主要来自灰区句的 LLM 定向外呼（不启用整页直送
  全文 LLM 的 level 3）；深度轮每页约数秒级，大站一轮明显变长；报告
  站点段首行列明「检查模式：深度（…）」。同一页正文未变下轮不重复付费。
- **模式切换轮**（快检↔深度互切的首轮）：深度账本里有快检不产出的 LLM
  灰区 sig，若照常差分会被批量误判「已修复」、再切回时批量误判「回归」。
  因此 state 记 `mode`（字段上线前的老 state 缺省视同快检），模式一变当轮：未变页也用新模式重检一遍（首次
  深度轮即全站补检，一次性成本），intersection 差分**不判已修复**（回归
  判定照常），报告加「模式切换轮」注记；下一轮起恢复正常判定。
- **失败不静默降级**：某页深度调用失败（入口拒/超时/响应坏）计入「抓取
  失败」清单并在报告点名，不会偷偷改用快筛凑数——快筛 sig 混进深度账本
  比缺一页入账更有误导性。
- 两种模式共用同一本 state/sig（串格式相同）；面板任务行会标注该轮是否
  深度轮。深度只是检测入口换线，不改变「只存 url/sha/sig、不落正文」的
  零正文边界（正文只在内存流转、POST 后即丢）。

## 处理建议与整改闭环

巡检发现的疑似错误不止于报告列表：管理台「明细」表每个带问题页有
「处理建议」按钮（`GET /patrol/page-issues?domain=&url=`，后台 spawn
`site-patrol page --url --json` 现场重抓该页）。逐条错误展平为「原文 →
建议修正 + 上下文高亮 + 错因说明」（规则层 correction，无自动建议的条目
标注需人工确认）。三道边界闸：站点须已登记、已授权，且 url 主机必须
就是该登记域名（或其子域），否则 400/404——不是通用代理抓取。

闭环四步（已用本机测试站实跑验证）：

1. 巡检发现：`run` 落盘新 sig，面板明细列出带问题页；
2. 出建议：「处理建议」逐页展示原文→建议，交人工确认后反馈站点方；
3. 复检自动核实：站点方修复后再 `run`，该 sig 进入 resolved（报告记
   「已修复」），面板明细显示「已标记修复 N 处」；
4. 复发报警：若修复后错误再现（含同签名错误），下轮 `run` 判「回归」
   并在报告单列，提醒整改被打回。

注：resolved/回归按 sig 粒度判定（跨页同签名错误会一并计入回归），
页面改版下线的页只报「改版/下线」不判修复（口径见上节）。

## 与 cec-corpus 的交接

`export` 写 `pages.jsonl`（每行 `{url,domain,title,text,fetched_at,fetcher:
"langfixer-export"}`）+ `meta.json`（来源、用途声明、计数）。cec-corpus 侧
`tools/ingest_export.py` 读它，走与 curl 通道同一道门（死页签名、自证）+
脱敏后进仓。导出演示站若已在仓（如 cfemg），ingest 预期**幂等重写**，
页数不变——看收/弃计数与 manifest 的 `fetcher` 字段判断，别被页数误导。
