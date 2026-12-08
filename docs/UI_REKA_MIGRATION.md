# Reka UI 整体换用方案（2026-12-08 定案）

> 决策链：评审指出 web-ui 自研控件「规范性差」→ 调研三代组件库
> （第一代全家桶 EP/Naive · 第二代 headless 原语+拷贝式 · 第三代动效优先）→
> 尤雨溪式立场「选模型不选库：行为外包、代码拥有」→ 定 **Reka UI 行为原语 +
> 视觉自持**，不引 Tailwind，不换设计身份。

## 1. 目标 / 非目标

**目标**
- 把「做得对」的部分（键盘导航、焦点管理、ESC/外点、ARIA 模式、浮层定位、
  表单语义）整体外包给 reka-ui 原语；
- 公共面逐字保留：每个切片换心后调用方零改动、类名不变；
- 行为可回归：每片过三关（vue-tsc / vitest / vite build）+ bundle 增量记账。

**非目标**
- ❌ 不引 Tailwind（scoped CSS + tokens.css 继续是唯一视觉源）；
- ❌ 不做库主题 token 化（没有库脸要洗）；
- ❌ 不换设计语言（衬线标题、圆角收紧、去 emoji 的调性不动）；
- ❌ 不碰业务组件（35 个 components/*.vue 只经由 ui/ 门面间接受惠）。

## 2. 现状盘点（src/ui/，481 行 17 个导出）

| 组件 | 行数 | 行为缺口（换心动机） | 处置 |
|---|---|---|---|
| LPopover | 47 | 手写 document 监听、无焦点管理、absolute 定位被容器裁剪 | ✅ **已换**（`1a5d667`） |
| LToaster + toast.ts | 35 | 无堆叠动画、无焦点圈闭、自动-dismiss 是裸 setTimeout | **S2** |
| LTable | 122 | 排序/选中/固定列逻辑手写，无虚拟滚动 | **S6**（TanStack） |
| LSelect | 21 | 原生 select——浏览器已给足 a11y，缺的是键盘 typeahead 与受控组合 | ✅ 收官已换（组合键盘+portal） |
| LSwitch | 19 | role/aria 已手写对——缺的是键盘组合与表单提交语义 | ✅ **S4 已换** |
| LCheckbox | 16 | 原生 input 的 a11y 本对；Reka 增量（indeterminate/分组）当前无使用场景 | ✅ 收官已换（as='label' 保点文字切换） |
| LSegmented | 24 | role=tablist 已挂——缺方向键导航与 roving tabindex | S4 |
| LDialog | 40 | 原生 `<dialog>` showModal——top layer + 焦点圈闭本来就有 | S5（仅当遇到裁切/嵌套需求） |
| LButton/LTag/LDot/LSection/LEmpty/LSidebar/LInput | ~150 | 纯视觉，无行为可外包 | **不动** |
| LProgress | 14 | 手写 role/aria——Reka 有 Progress 原语 | ✅ 收官已换 |

## 3. 换用映射（reka-ui 2.12 原语）

| 自研 | Reka 原语 | 白拿的能力 |
|---|---|---|
| LPopover | `PopoverRoot/Anchor/Content` | 已落地：DismissableLayer、焦点、floating 定位 |
| LToaster | `ToastRoot/ToastProvider…`（Toaster 家族） | 堆叠管理、promise toast、dismiss 语义 |
| LSegmented | `TabsRoot/TabsIndicator/TabsTrigger` | 方向键 roving tabindex、indicator 动效钩子 |
| LDialog | `DialogRoot/Portal/Content/Close` | portal 防裁切、焦点圈闭、多层叠加 |
| LSelect/LCheckbox/LSwitch | `SelectRoot…/CheckboxRoot/SwitchRoot` | 表单语义、组合键盘 |
| LTable 逻辑层 | **TanStack Table**（vanilla headless）+ `@tanstack/vue-virtual` | 排序/筛选/行选择/虚拟滚动逻辑 |

**不用的**：Reka 的纯样式件（Button/Card 等）、Calendar/DatePicker
（LangFixer 无此需求）、Tooltip（现有 title 属性够用，除非专项补）。

## 4. 切片顺序（一片一提交，依次执行）

| 片 | 内容 | 动机强度 | 预估 |
|---|---|---|---|
| S1 ✅ | LPopover | 高（8 调用方、裁切实伤） | 已完成 |
| S2 | LToaster 换 Toast 家族；34 个调用方零改动 | 高（反馈是产品主线） | ✅ `94ff070`（踩坑：ToastAnnounce 非公开导出） |
| S3 | LSegmented 换 Tabs 家族（评测中心 tab 栏首当其冲） | 中（键盘导航实缺） | ✅ `ff4023b`（CSS 零改动，选择器照旧命中） |
| S4 | LSwitch 换 SwitchRoot；LCheckbox 登记为保留原生例外 | 中 | ✅ 本提交 |
| S5 | LDialog 换 Dialog 家族（收官收编）；::backdrop 换真实 Overlay | 低（原生够用）但用户令全量 | ✅ `316f39d` |
| S6 | LTable 逻辑层换 TanStack + 虚拟滚动（评测报告表 2000+ 行场景） | 高（性能+规范双收） | ✅ `766bdfe`（>300 行自动虚拟，排序进行模型） |

**每片验收**：三关绿 + 公共面 diff=0 + 调用方零改动 + `npm run build` 产物
体积增量记录进提交信息（reka 按需 tree-shake，预期单片 <15 kB gzip）。

## 5. 样式纪律

- tokens.css / ui.css 仍是唯一视觉源；Reka 件只贡献行为与定位，
  类名（`l-toast`、`l-seg` 等）全部保留；
- 浮层家族统一 Reka 的 fixed 定位模型（floating-ui 接管 top/left），
  ui.css 里撤掉对应的手工 position 规则——每片顺手清一处；
- portal 挂 body 后 z-index 分层：面板 30、toast 40、dialog 50 写进 tokens
  注释，避免跨片互相压盖。

## 6. 风险与对策

| 风险 | 对策 |
|---|---|
| reka-ui  minor 升级改行为 | 锁 `^2.12`，升级走专项验证片 |
| vue peer ≥3.5.22 与 lock 漂移 | 已解 3.5.43，lock 已入库 |
| portal 与 Tauri webview / Caddy `/app/` 子路径 | portal 是 DOM 级 teleport，与 URL base 无关；S2 在桌面端跑一次冒烟 |
| bundle 膨胀（在线版小流量通道） | 每片记账；超限（累计 >40 kB gzip）则停片重审 |
| 单人维护面（reka 社区小于 EP） | 只依赖 8 个稳定原语，不碰生态周边 |

## 7. 完成定义

S1–S4 落地 + S6 出数（虚拟滚动在 2000 行报告表上 P95 改善有读数）后，
ui/ 的行为面全部由原语供给；此文档退役，残留经验并入 UI_REDESIGN.md。

**2026-12-08 收官记录**：S1–S4、S6 全部落地（`1a5d667` → `766bdfe` 五提交），
调用方累计 63 处零改动；唯二行为差异已登记（排序三击循环、toast 播报
交由 Viewport）；bundle 增量 raw 约 +86 kB（gzip 约 +25 kB，预算内）。

**同日全量收官**（`316f39d`）：LDialog（S5 收编）/LSelect/LCheckbox/LProgress
四件一并换心；例外全部销案——原语家族覆盖 12/17 导出，剩余 5 件
（LButton/LTag/LDot/LSection/LEmpty/LSidebar/LInput 中的纯视觉件）无
原语可换也不需换。待办仅剩：在真实 2000 行报告表上补一条 P95 读数后，
此文档退役。