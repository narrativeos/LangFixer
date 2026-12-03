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
  export/             # export 产物（gitignore）
```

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

# 登记判形（只取首页，trs 判形必要时再取 1 个栏目页；输出登记候选 JSON，不落正文）
cargo run -p site-patrol -- probe --domain www.cmpbook.com
```

- `shape`：`trs_index`（TRS 柱目分页）| `id_sweep`（`--url-template` 含
  `{id}` + `--id-range a,b`）| `link_seed`（`--seeds` 列表页绝对 URL 逗号串，
  抽一跳 `article_re` 匹配的链接；query 分页站/MVC 站通用）。
- 登记与巡检发起都可走管理台「站点巡检」面板：「添加站点」**只需填域名**，
  形态、栏目/种子、正文正则由后台 spawn `probe` 自动判形适配（只取首页
  +必要时 1 个栏目页，属登记适配而非巡检监控；不满意可展开「高级」手动
  指定，显式字段永远优先于探测）；站点表「巡检」后台发起一轮
  （POST `/patrol/run`，面板实时展日志、可终止；任务表仅内存，
  巡检结果照常落 `patrol/` 文件）；写面与设置写入同一授权口径。
  导出仍只走下面的 CLI。
- `run` 默认实时逐页打日志（`[n/total] url → 复用/新筛/壳页/失败`），
  调试时便于盯过仓过程；不要日志加 `--quiet`。
- 抓取串行 + 300ms 间隔；https 失败自动降级 http（未显式 `--scheme` 时）。
- 页 sha 未变则复用上次 sig（不重筛）；死页签名（「没有办法找到」等）与
  <120 字壳页自动跳过；非 UTF-8 页计失败并在报告注明。
- 差分口径：`新增`= 上次 state 没有的 sig；`遗留`= 两边都有；
  `修复`= 同页上次有本次无（入 resolved 集）；`回归`= resolved 再次出现；
  上轮有本轮枚举不到的页只报「改版/下线」，不判修复。

## 与 cec-corpus 的交接

`export` 写 `pages.jsonl`（每行 `{url,domain,title,text,fetched_at,fetcher:
"langfixer-export"}`）+ `meta.json`（来源、用途声明、计数）。cec-corpus 侧
`tools/ingest_export.py` 读它，走与 curl 通道同一道门（死页签名、自证）+
脱敏后进仓。导出演示站若已在仓（如 cfemg），ingest 预期**幂等重写**，
页数不变——看收/弃计数与 manifest 的 `fetcher` 字段判断，别被页数误导。
