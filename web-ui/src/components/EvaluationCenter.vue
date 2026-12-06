<script setup lang="ts">
/**
 * 测评中心 — 顶层视图（运营台侧栏「测评中心」，与进化中心平级；2026-12 从
 * EvolutionCenter.vue「测评」tab 拆出，见 EVOLUTION.md §3）
 *
 * 2026-12 design-flow「eval-center-redesign」：单页长滚动 → 三 tab 工作台
 * （发起评测 / 历史报告 / 离线厂商）+ 渐进披露 + 白话解读 + 完整错误/空状态/回退。
 * 屏幕地图见 .design-flow/eval-center-redesign/flow.yaml（E00-E03 / R01-R03 /
 * O01-O03 / X01-X05）。只动展示层：打分管道、报告结构、接口不变。
 *
 * 2026-12 design-flow「vendor-eval-scenarios」：「离线厂商」tab 升级「厂商评测」——
 * 根屏 V00 按对接方式分两场景（A 厂商给 API·实调臂 / B 厂商只收文件·文件臂），
 * V01 已接入列表（「评测」直达预勾选表单）/ V02 接入指引 / X06 空态 / X07 屏内解释；
 * 报告屏（V04）按臂型加场景注记（A 实调摘要 / B 回收质量）。屏幕地图见
 * .design-flow/vendor-eval-scenarios/flow.yaml。依旧只动展示层，接口零改动。
 *
 * P0 测评闭环的「测试」环节：发起评测（基准/臂/模式/消融/句数）→ 任务进度 →
 * 报告（总体 + 层级归因表 + 漏斗表）→ 历史报告 + A/B diff → provider 矩阵（C03）
 * → 离线臂（文件臂）任务包导出 / 交付物回收（docs/EVAL_PROVIDERS.md §9）。
 *
 * 数据源 = `datasets/eval_server.py`（:4807），经 api-server `/gec/eval/*` 代理与
 * 桌面端 Tauri 命令镜像；服务未运行时顶部 X01 横幅提示，不阻断主链路。
 * 反思 / 训练 / 贡献与轮次 / 端点管理 / 可观测仍在 EvolutionCenter.vue；
 * 进化中心闭环导览的「测评」步经 store.requestNav('eval') 跳回本视图。
 */
import { ref, computed, onMounted, onBeforeUnmount, watch } from 'vue'
import { errMsg } from '../lib/err'
import { fmtNum, formatWhen, pct } from '../lib/format'
import { EVAL_DEFAULTS } from '../lib/eval'
import { useEvalReports } from '../composables/useEvalReports'
import { useGecStore } from '../stores/gec'

import {
  LButton,
  LCheckbox,
  LEmpty,
  LProgress,
  LSection,
  LSegmented,
  LSelect,
  LInput,
  LTable,
  LTag,
  toast,
} from '../ui'
import type { LColumn } from '../ui'
import { api } from '../api/client'
import type {
  EvalRunRequest,
  EvalJob,
  EvalCompareEntry,
  EvalLayerStats,
  EvalReport,
  EvalReportSummary,
  OfflineIngestResult,
  OfflineRun,
  ProviderEndpointView,
} from '../types'

/** 跨视图导航（V01/V02「看端点」→ 进化中心 · 端点管理 tab） */
const store = useGecStore()

// ─────────────────────────── 运行表单 ───────────────────────────

const BENCHMARKS = [
  { id: 'mucgec', name: 'MuCGEC（zh · F0.5）', splits: ['dev'] },
  { id: 'cscd', name: 'CSCD（zh · F1）', splits: ['cscd', 'sig15', 'med', 'law'] },
  { id: 'nacgec', name: 'NaCGEC（zh · F0.5）', splits: ['nacgec'] },
  // CTCDataset 原生（母语者）集：真实流量代理与泛化性；datasets/prepare_ctc.py
  { id: 'cscdns', name: 'CSCD-NS 原生微博（zh · F1）', splits: ['cscdns'] },
  { id: 'nlpcc23', name: 'NLPCC2023 task8（zh · F1）', splits: ['nlpcc23'] },
  { id: 'sig13', name: 'SIGHAN-2013 修订（zh · F1）', splits: ['sig13'] },
  { id: 'sig14', name: 'SIGHAN-2014 修订（zh · F1）', splits: ['sig14'] },
  { id: 'cctc', name: 'CCTC 跨句（zh · F0.5）', splits: ['cctc'] },
  { id: 'midu', name: '蜜度 2022 真实场景（zh · F0.5）', splits: ['midu'] },
  { id: 'miduf', name: '蜜度 2022 决赛（zh · F0.5）', splits: ['miduf'] },
  { id: 'ctc21', name: 'CTC2021 校对集（zh · F0.5）', splits: ['ctc21'] },
  { id: 'jfleg', name: 'JFLEG（en · F0.5）', splits: ['dev', 'test'] },
]
/** 公共默认参数见 lib/eval.ts（EVAL_DEFAULTS 单一来源，与进化中心一键贡献测量共用） */
const form = ref<EvalRunRequest>({ ...EVAL_DEFAULTS, ablation: null, fresh: false })
const ablDecision = ref(false)
const ablL3 = ref(false)
const ablKnowledge = ref(false)
const models = ref<{ id: string; name: string }[]>([])

/** 默认评测参数（「一键默认评测」用：MuCGEC dev / 当前臂 / 漏斗模式 / 200 句） */
const DEFAULT_FORM: EvalRunRequest = { ...EVAL_DEFAULTS, ablation: null, fresh: false }
/** 高级选项折叠（T2-2）：E01 自定义表单的展开开关 */
const evalAdvanced = ref(false)
/** 厂商入口标记（V03）：从「厂商评测」列表「评测」进入时置真，
 *  back-row 额外显示「取消，返回厂商列表」；openCustomForm / resetToStart 重置 */
const vendorEntry = ref(false)

// ─────────────────── 视图导航（design-flow: eval-center-redesign · 三 tab 工作台） ───────────────────
/** 持久 tab 栏：发起评测 / 历史报告 / 厂商评测 */
const activeTab = ref<'eval' | 'reports' | 'offline'>('eval')
/** 历史报告 tab 内子视图：列表（R01）/ A/B 对比（R02）/ provider 矩阵（R03） */
const reportsView = ref<'list' | 'compare' | 'matrix'>('list')
/** 厂商评测 tab 内子视图（vendor-eval-scenarios）：hub = V00 场景选择（根屏）/
 *  vendors = V01 已接入列表 / guide = V02 接入指引 / ledger = O01 台账 /
 *  ingest = O02 回收 / run = O03 跑臂；tab 切回保留位置（与 reportsView 一致） */
const offlineView = ref<'hub' | 'vendors' | 'guide' | 'ledger' | 'ingest' | 'run'>('hub')
/** 测评服务（eval_server :4807）不可达 → 顶部 X01 横幅 */
const serviceDown = ref(false)
/** X04 已跑过提醒（导出命中）/ X05 回收被拒（gold 已发新版） */
const dupReminder = ref(false)
const rejectNotice = ref(false)
/** 离线臂正在跑的厂商名（O03 标题 / 配置行用） */
const runningOfflineVendor = ref('')

function startDefaultRun() {
  form.value = { ...DEFAULT_FORM }
  ablDecision.value = false
  ablL3.value = false
  ablKnowledge.value = false
  evalAdvanced.value = false
  activeTab.value = 'eval'
  void startRun()
}

const currentBm = computed(() => BENCHMARKS.find((b) => b.id === form.value.benchmark) ?? BENCHMARKS[0])
const armOptions = computed(() => [
  { id: 'current', name: '当前设置（不切换）' },
  ...models.value,
])

// ─────────────────────── 任务轮询 ───────────────────────

const job = ref<EvalJob | null>(null)
const running = ref(false)
let pollTimer: number | null = null
let pollAborted = false

async function startRun() {
  const ablation: { decision?: boolean; l3?: boolean; knowledge?: boolean } = {}
  if (ablDecision.value) ablation.decision = false
  if (ablL3.value) ablation.l3 = false
  if (ablKnowledge.value) ablation.knowledge = false
  const base: EvalRunRequest = {
    ...form.value,
    split: form.value.split || null,
    ablation: Object.keys(ablation).length ? ablation : null,
  }
  // 第三批：勾选 provider 臂 = 同批多臂（当前臂在前，串行执行）；batch_id 串联，
  // 冒烟策略服务端批次锁同批拒改（409）；一次发起 = 新批次
  const withProvider = providerSel.value.length > 0
  const arms = withProvider
    ? [...new Set([base.arm ?? 'current', ...providerSel.value])]
    : [base.arm ?? 'current']
  const batchId = withProvider
    ? `batch-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`
    : null
  running.value = true
  pollAborted = false
  report.value = null
  try {
    for (const arm of arms) {
      const body: EvalRunRequest = { ...base, arm, smoke_policy: smokePolicy.value }
      if (batchId) body.batch_id = batchId
      const r = await api.runEval(body)
      job.value = {
        id: r.job_id,
        status: 'pending',
        progress: { done: 0, total: base.subset ?? 0 },
        created_at: new Date().toISOString(),
      }
      const j = await pollJob(r.job_id)
      if (j.report_id) await loadReport(j.report_id)
      await loadReports()
      // 本批已发生实调 → 批内后续臂显示「已批准」不再拦
      if (withProvider) providerApproved.value = true
      if (pollAborted) break
    }
  } catch (e) {
    toast(`评测发起失败：${errMsg(e)}`, 'danger')
  } finally {
    running.value = false
  }
}

/** 单臂轮询 Promise 化（复用 pollTimer，卸载清理语义不变） */
function pollJob(id: string): Promise<EvalJob> {
  return new Promise((resolve, reject) => {
    const step = () => {
      api
        .evalJob(id)
        .then((j) => {
          job.value = j
          if (j.status === 'done') resolve(j)
          else if (j.status === 'error') reject(new Error(j.error || '评测失败'))
          else if (pollAborted) reject(new Error('页面已离开，停止进度轮询'))
          else pollTimer = window.setTimeout(step, 3000)
        })
        .catch((e) => reject(new Error(`进度查询失败：${errMsg(e)}`)))
    }
    step()
  })
}

// ─────────────────────────── 报告 ───────────────────────────

const report = ref<EvalReport | null>(null)
// 历史报告列表：与进化中心「贡献与轮次」共用同一拉取实现（含加载态 + 降级提示）
const { reports, reportsLoading, loadReports } = useEvalReports()

async function loadReport(id: string) {
  try {
    report.value = await api.getEvalReport(id)
  } catch (e) {
    toast(`报告加载失败：${errMsg(e)}`, 'danger')
  }
}

/** gold 指纹短形（sha256:hex… → 前 8 位，与服务端 G.digest8 一致） */
function digest8(d: string): string {
  const hex = d.includes(':') ? d.split(':')[1] : d
  return hex.slice(0, 8)
}

/** 报告头副标题：相对时间/句数/标准答案修改处数 + 数据集封存物 name@version·digest */
const reportDesc = computed(() => {
  const r = report.value
  if (!r) return ''
  const ds = r.dataset ? ` · ${r.dataset.name}@${r.dataset.version} digest=${digest8(r.dataset.digest)}` : ''
  return `${formatWhen(r.ts)} · ${r.n_sentences} 句 · 标准答案修改 ${r.n_gold_edits} 处` + ds
})

// A/B 对比：选两份报告并排 diff
const compareA = ref('')
const compareB = ref('')
const reportA = ref<EvalReport | null>(null)
const reportB = ref<EvalReport | null>(null)

async function loadCompare() {
  if (!compareA.value || !compareB.value) return
  try {
    reportA.value = await api.getEvalReport(compareA.value)
    reportB.value = await api.getEvalReport(compareB.value)
  } catch (e) {
    toast(`对比加载失败：${errMsg(e)}`, 'danger')
  }
}

// ───── 第三批：外部端点（provider）臂 · 同批多臂 · 冒烟批次锁 ─────

type SmokePolicy = 'smoke_then_full' | 'smoke_only' | 'full'
const SMOKE_POLICY_OPTIONS: { value: SmokePolicy; label: string }[] = [
  { value: 'smoke_then_full', label: '冒烟先行→全量' },
  { value: 'smoke_only', label: '仅冒烟' },
  { value: 'full', label: '直接全量' },
]
const smokePolicy = ref<SmokePolicy>('smoke_then_full')
const providers = ref<ProviderEndpointView[]>([])
/** 勾选的 provider 臂名集合（端点 arm_name = provider:<identity>[@实例]） */
const providerSel = ref<string[]>([])
/** 实调授权：每数据集一次显式批准（换数据集重置；批内不重复拦） */
const providerApproved = ref(false)

async function loadProviders() {
  try {
    providers.value = (await api.providersList()).endpoints
  } catch {
    /* 端点管理不可用（含桌面形态）：仅普通臂可用 */
  }
}

function toggleProviderArm(arm: string, on: boolean) {
  const s = new Set(providerSel.value)
  if (on) s.add(arm)
  else s.delete(arm)
  providerSel.value = [...s]
}

// 换数据集（基准/子集）→ 实调授权需重新显式确认
watch(
  () => [form.value.benchmark, form.value.split],
  () => {
    providerApproved.value = false
  },
)

/** 历史命中：同 bench+split+臂已有报告 → 默认复用缓存不重复实调；fresh = 强制重调 */
const providerReuseHint = computed(() => {
  if (!providerSel.value.length) return ''
  const hits = reports.value.filter(
    (r) =>
      r.benchmark === form.value.benchmark &&
      (r.split ?? null) === (form.value.split ?? null) &&
      providerSel.value.includes(r.arm),
  )
  return hits.length
    ? `${hits.map((h) => h.arm).join('、')} 已有历史结果：默认复用（不重复实调）；需强制重调请勾 fresh`
    : ''
})

// ───── 离线臂（文件臂）：无 API 厂商的任务包导出 / 交付物回收 / 台账（docs/EVAL_PROVIDERS.md §9）─────

type OfflineRunRow = OfflineRun & { orun_id: string }
const offlineRunsMap = ref<Record<string, OfflineRun>>({})
const offlineBusy = ref(false)
const offlineIngestBusy = ref(false)
const offlineVendor = ref('')
const offlineConfirm = ref(false)
const offlineForce = ref(false)
const offlineLast = ref<OfflineIngestResult | null>(null)
const offlineFileEl = ref<HTMLInputElement | null>(null)
/** 当前要点回收的任务包（文件选择器回调时定位目标行） */
let offlineIngestTarget = ''

const offlineRunList = computed<OfflineRunRow[]>(() =>
  Object.entries(offlineRunsMap.value)
    .map(([orun_id, r]) => ({ orun_id, ...r }))
    .sort((a, b) => (a.exported_at < b.exported_at ? 1 : -1)),
)

async function loadOfflineRuns() {
  try {
    offlineRunsMap.value = await api.offlineRuns()
  } catch {
    /* 测评服务未运行：离线台账置空不弹错（X01 横幅统一提示） */
    offlineRunsMap.value = {}
  }
}

async function exportOfflinePackage() {
  offlineBusy.value = true
  try {
    const r = await api.offlineExport({
      benchmark: form.value.benchmark,
      split: form.value.split || null,
      confirm: offlineConfirm.value,
    })
    toast(`任务包已导出：${r.n_samples} 句——台账行内「下载任务包」取 task.docx 交厂商`, 'ok')
    dupReminder.value = false
    await loadOfflineRuns()
  } catch (e) {
    const m = errMsg(e)
    if (m.includes('已跑过提醒')) {
      dupReminder.value = true // X04：O01 内横幅（重发=新批 / 取消）
    } else toast(`任务包导出失败：${m}`, 'danger')
  } finally {
    offlineBusy.value = false
  }
}

/** File → base64（DataURL 截头部；docx 几 MB 量级，不走 octet-stream 是为了复用 JSON 转发代理） */
function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const fr = new FileReader()
    fr.onload = () => {
      const s = String(fr.result)
      resolve(s.slice(s.indexOf(',') + 1))
    }
    fr.onerror = () => reject(fr.error ?? new Error('文件读取失败'))
    fr.readAsDataURL(file)
  })
}

function pickOfflineArtifact(orunId: string) {
  offlineIngestTarget = orunId
  offlineFileEl.value?.click()
}

async function onOfflineArtifactPicked(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file || !offlineIngestTarget) return
  offlineIngestBusy.value = true
  try {
    const r = await api.offlineIngest({
      orun_id: offlineIngestTarget,
      vendor: offlineVendor.value.trim() || 'vendor',
      artifact_base64: await fileToBase64(file),
      force: offlineForce.value,
    })
    offlineLast.value = r
    rejectNotice.value = false
    toast(
      `回收完成：${r.vendor} 提案 ${r.n_proposals} 条 · 降级 ${r.downgraded} · 无署名 ${r.unattributed} · 锚点窗口 ${r.windows}（臂 ${r.arm}）`,
      'ok',
    )
    await loadOfflineRuns()
  } catch (e) {
    const m = errMsg(e)
    if (m.includes('已发新版')) rejectNotice.value = true // X05：force 强行回收 / 取消
    else toast(`交付物回收失败：${m}`, 'danger')
  } finally {
    offlineIngestBusy.value = false
  }
}

/** file:<vendor> 臂打分：与在线臂同管道；离线臂零实调，冒烟策略直接 full */
async function runOfflineArm(run: OfflineRunRow, vendor: string) {
  running.value = true
  pollAborted = false
  report.value = null
  try {
    const body: EvalRunRequest = {
      benchmark: run.benchmark,
      split: run.split ?? null,
      arm: `file:${vendor}`,
      mode: 'capability',
      subset: null,
      seed: 42,
      workers: 8,
      smoke_policy: 'full',
    }
    const r = await api.runEval(body)
    job.value = {
      id: r.job_id,
      status: 'pending',
      progress: { done: 0, total: run.n_samples },
      created_at: new Date().toISOString(),
    }
    const j = await pollJob(r.job_id)
    if (j.report_id) await loadReport(j.report_id)
    await loadReports()
    activeTab.value = 'eval' // O03 → E03：离线臂完成直接看报告
    offlineView.value = 'ledger'
  } catch (e) {
    toast(`离线臂评测发起失败：${errMsg(e)}`, 'danger')
  } finally {
    running.value = false
  }
}

// C03 provider 矩阵：当前基准同 gold digest 下每臂最新报告并排（增量列基于 current 基线）
const matrixEntries = ref<EvalCompareEntry[]>([])
const matrixLoading = ref(false)

async function runProviderMatrix() {
  const inBm = reports.value.filter((r) => r.benchmark === form.value.benchmark && r.digest)
  if (!inBm.length) {
    toast('该基准还没有带 gold 指纹的报告；先发起一次评测', 'warn')
    return
  }
  // 报告列表新→旧：锁最新 digest（E5 跨版本拒比），每臂取最新一份
  const digest = inBm[0].digest
  const seen = new Set<string>()
  const ids: string[] = []
  for (const r of inBm) {
    if (r.digest !== digest || seen.has(r.arm)) continue
    seen.add(r.arm)
    ids.push(r.id)
  }
  matrixLoading.value = true
  try {
    const c = await api.evalCompare(ids)
    matrixEntries.value = c.reports
  } catch (e) {
    matrixEntries.value = []
    toast(`provider 矩阵生成失败：${errMsg(e)}`, 'danger')
  } finally {
    matrixLoading.value = false
  }
}

const matrixCols: LColumn<EvalCompareEntry>[] = [
  { key: 'arm', label: '臂' },
  { key: 'f_beta', label: 'Fβ', width: '80px', align: 'right' },
  { key: 'incremental_recall', label: '增量召回', width: '90px', align: 'right' },
  { key: 'incremental_fp', label: '增量 FP', width: '80px', align: 'right' },
  { key: 'latency_ms_p95', label: 'p95', width: '80px', align: 'right' },
  { key: 'consistency', label: '一致率', width: '80px', align: 'right' },
  { key: 'note', label: '备注', width: '170px' },
]

// ───── 厂商评测（design-flow: vendor-eval-scenarios · V00 场景选择 / V01 列表 / V02 指引 / V04 注记）─────

/** 可实调判定（V00 计数 / 卡 A 标签 / V01 行状态共用）：上线 + 探测过 + 熔断未开 */
function vendorEvaluable(ep: ProviderEndpointView): boolean {
  return ep.enabled && ep.gate_passed && ep.breaker_state !== 'open'
}
/** V00 卡 A 状态行：可评测端点数 */
const vendorEvaluableCount = computed(() => providers.value.filter(vendorEvaluable).length)
/** V00 卡 A 每端点标签的悬停解释 */
function vendorTagTitle(ep: ProviderEndpointView): string {
  if (!ep.enabled) return '端点已下线，评测不会调用'
  if (!ep.gate_passed) return '已上线但 E6 探测未通过，实调会被门禁拦下'
  if (ep.breaker_state === 'open') return '连续失败触发熔断，调用被暂时拦下'
  if (ep.breaker_state === 'half-open') return '熔断冷却后试探恢复中'
  return '已上线 · E6 探测通过 · 熔断器 closed'
}
/** V00 卡 B 状态行：批次数 / 已回收厂商数 / 提案总数（遍历台账 vendors） */
const offlineStats = computed(() => {
  const vendors = new Set<string>()
  let proposals = 0
  for (const run of offlineRunList.value) {
    for (const [name, v] of Object.entries(run.vendors)) {
      vendors.add(name)
      proposals += v.n_proposals
    }
  }
  return { batches: offlineRunList.value.length, vendors: vendors.size, proposals }
})

interface VendorRow {
  /** 端点 id（LTable row-key 用） */
  id: string
  ep: ProviderEndpointView
  /** ok 可评测 / warn 探测未过 / break 熔断中 / off 已下线 */
  status: 'ok' | 'warn' | 'break' | 'off'
  statusText: string
  tone: 'ok' | 'warn' | 'danger' | 'neutral'
  /** X07 屏内解释横幅正文 */
  explain: string
  latestReport: EvalReportSummary | null
}
/** V01 列表行；状态判定优先级：已下线 > 探测未过 > 熔断中 > 可评测 */
const vendorRows = computed<VendorRow[]>(() =>
  providers.value.map((ep) => {
    let status: VendorRow['status'] = 'ok'
    let statusText = '可评测'
    let tone: VendorRow['tone'] = 'ok'
    let explain = ''
    if (!ep.enabled) {
      status = 'off'
      statusText = '已下线'
      tone = 'neutral'
      explain = '端点已下线（enabled=false），评测不会调用它。到端点管理重新上线、E6 探测通过后即可评测。'
    } else if (!ep.gate_passed) {
      status = 'warn'
      statusText = '探测未过'
      tone = 'warn'
      explain =
        '端点已登记上线，但 E6 探测（样例句实调）未通过——实调会被门禁拦下，评测表单里该臂置灰。常见原因：鉴权失败（Key / appId 错）、端点不可达、响应字段路径与兼容层不符。'
    } else if (ep.breaker_state === 'open') {
      status = 'break'
      statusText = '熔断中'
      tone = 'danger'
      explain = '连续失败触发了熔断器，调用被暂时拦下。冷却结束或修好配置后会自动半开重试；急用可去端点管理核对配置。'
    }
    const latestReport = reports.value.find((r) => r.arm === ep.arm_name) ?? null
    return { id: ep.id, ep, status, statusText, tone, explain, latestReport }
  }),
)
const vendorCols: LColumn<VendorRow>[] = [
  { key: 'arm', label: '厂商（臂名）' },
  { key: 'status', label: '状态', width: '150px' },
  { key: 'fingerprint', label: '配置指纹', width: '140px' },
  { key: 'latest', label: '最新报告', width: '140px' },
  { key: 'ops', label: '操作', width: '90px' },
]
/** X07：屏内展开解释的端点 id（null = 收起；不做独立屏） */
const blockedVendorId = ref<string | null>(null)
const blockedRow = computed(() => vendorRows.value.find((r) => r.ep.id === blockedVendorId.value) ?? null)
function showBlocked(ep: ProviderEndpointView) {
  blockedVendorId.value = ep.id
}
function dismissBlocked() {
  blockedVendorId.value = null
}

/** V04 场景注记 A：报告带端点实调摘要（只用 EvalReport.provider 现有字段，不发明成本/增量） */
const providerReportNote = computed(() => {
  const p = report.value?.provider
  if (!p) return null
  const latency: string[] = []
  if (p.latency_ms_p95 != null) latency.push(`延迟 p95 ${p.latency_ms_p95}ms`)
  if (p.latency_ms_p50 != null) latency.push(`p50 ${p.latency_ms_p50}ms`)
  return {
    identity: p.identity,
    armName: p.arm_name,
    latency: latency.length ? `本次实调：${latency.join(' · ')}。` : '',
  }
})
/** V04 场景注记 B：file:<vendor> 臂 → 从离线台账取该厂商回收质量 */
const offlineReportNote = computed(() => {
  const arm = report.value?.arm ?? ''
  if (!arm.startsWith('file:')) return null
  const vendor = arm.slice('file:'.length)
  for (const run of offlineRunList.value) {
    const v = run.vendors[vendor]
    if (v) {
      return { vendor, n_proposals: v.n_proposals, downgraded: v.downgraded, unattributed: v.unattributed }
    }
  }
  return null
})

// ─────────────────────── 视图导航动作（design-flow 屏幕跳转） ───────────────────────

/** 回到发起评测默认屏（E00）：清进度 / 报告 / 高级展开 */
function resetToStart() {
  report.value = null
  job.value = null
  evalAdvanced.value = false
  vendorEntry.value = false
  activeTab.value = 'eval'
}
/** 展开自定义评测表单（E01）；厂商入口标记在此重置（V03 入口态由 evalProviderArm 置真） */
function openCustomForm() {
  evalAdvanced.value = true
  vendorEntry.value = false
  activeTab.value = 'eval'
}
/** 历史报告 / 最近报告点报告名 → 载入并跳到评测 tab 的报告屏（E03） */
async function gotoReport(id: string) {
  await loadReport(id)
  activeTab.value = 'eval'
}
/** 厂商评测：回场景选择根屏（V00），顺带收起 X07 解释横幅 */
function gotoVendorHub() {
  offlineView.value = 'hub'
  blockedVendorId.value = null
}
/** V01「评测」→ V03：切到发起评测 tab 开自定义表单，臂已预勾选（实调授权仍需显式勾） */
function evalProviderArm(arm: string) {
  toggleProviderArm(arm, true)
  providerApproved.value = false
  openCustomForm()
  vendorEntry.value = true
}
/** V03 back-row「取消，返回厂商列表」（厂商评测入口进入时） */
function cancelVendorEntry() {
  vendorEntry.value = false
  activeTab.value = 'offline'
  offlineView.value = 'vendors'
}
/** V01/V02/X07「看端点」：跨视图导航到进化中心 · 端点管理 tab */
function openEndpointAdmin() {
  store.requestNav('evolution')
  store.requestNavTab('providers')
}
/** 最近报告速览 → 最新一份 */
function openLatestReport() {
  const latest = reports.value[0]
  if (latest) void gotoReport(latest.id)
}
/** 历史报告 → A/B 对比（R02）：先载入选中两份 */
function openCompare() {
  reportsView.value = 'compare'
  void loadCompare()
}
/** 报告屏「发起 A/B 对比」→ 历史报告 tab，预填 A 待选 B */
function startCompareFromReport() {
  compareA.value = report.value?.id ?? ''
  reportsView.value = 'list'
  activeTab.value = 'reports'
}
/** 历史报告 → 列表（R01） */
function gotoReportsList() {
  reportsView.value = 'list'
  activeTab.value = 'reports'
}
/** 历史报告 → provider 矩阵（R03） */
function openMatrix() {
  reportsView.value = 'matrix'
  void runProviderMatrix()
}
/** 离线台账 → 回收交付物（O02） */
function openIngest(orunId: string) {
  offlineIngestTarget = orunId
  offlineView.value = 'ingest'
}
/** 离线台账「下载任务包」→ task.docx 进浏览器下载（web blob / 桌面 base64 在 client 抹平） */
const downloadingPackage = ref(false)
async function downloadPackage(orunId: string) {
  downloadingPackage.value = true
  try {
    await api.offlinePackageDownload(orunId)
  } catch (e) {
    toast(`任务包下载失败：${errMsg(e)}`, 'danger')
  } finally {
    downloadingPackage.value = false
  }
}
/** 离线台账「跑 file:<vendor>」→ 跑臂屏（O03） */
function runArmFromLedger(row: OfflineRunRow, vendor: string) {
  runningOfflineVendor.value = vendor
  offlineView.value = 'run'
  void runOfflineArm(row, vendor)
}
/** 回收成功（O02）→ 跑离线臂（O03） */
function runIngestedArm(vendor: string) {
  const run = offlineRunsMap.value[offlineIngestTarget]
  if (!run) return
  runningOfflineVendor.value = vendor
  offlineView.value = 'run'
  void runOfflineArm({ orun_id: offlineIngestTarget, ...run }, vendor)
}
/** X04「重发=新批」：勾 confirm 后重导 */
function reexportAsNewBatch() {
  offlineConfirm.value = true
  dupReminder.value = false
  void exportOfflinePackage()
}
/** X05「force 强行回收」：勾 force 后重选 .docx */
function forceReingest() {
  offlineForce.value = true
  rejectNotice.value = false
  offlineFileEl.value?.click()
}
/** 探测测评服务（eval_server :4807）可达性（X01 横幅） */
async function probeService() {
  try {
    await api.offlineRuns()
    serviceDown.value = false
  } catch {
    serviceDown.value = true
  }
}
/** X01「重试」：重探服务并刷新各列表 */
async function retryService() {
  await probeService()
  if (!serviceDown.value) {
    void loadReports()
    void loadOfflineRuns()
    void loadProviders()
  }
}
/** 最近报告速览的结论标签（按 r_strict 粗分，口头参考） */
function summaryVerdict(
  r: EvalReportSummary,
): { tone: 'ok' | 'warn' | 'danger'; text: string } | null {
  const v = r.r_strict
  if (v == null) return null
  if (v >= 0.8) return { tone: 'ok', text: '整体不错' }
  if (v >= 0.5) return { tone: 'warn', text: '还有提升空间' }
  return { tone: 'danger', text: '需要重点调优' }
}
const latestReport = computed(() => reports.value[0] ?? null)
const latestVerdict = computed(() => (latestReport.value ? summaryVerdict(latestReport.value) : null))

// ─────────────────────── 层级展示 ───────────────────────

const LAYER_ORDER = ['rule', 'decision', 'knowledge', 'feature', 'statistical', 'llm']
const LAYER_NAMES: Record<string, string> = {
  rule: '① 规则',
  decision: '② 决策',
  knowledge: '②.5 知识',
  feature: '③-F L3',
  statistical: '③-S 统计',
  llm: '③ LLM',
}

const layerRows = computed<LayerView[]>(() => {
  if (!report.value) return []
  return LAYER_ORDER.filter((k) => report.value!.layers[k]).map((k) => ({
    name: LAYER_NAMES[k] ?? k,
    ...report.value!.layers[k],
  }))
})

// ─────────────────────── 报告白话化（普通用户可读） ───────────────────────

/** 臂人话名：'current' → 当前设置；其余（模型 id / file:<vendor>）原样 */
function armLabel(arm: string): string {
  return arm === 'current' ? '当前设置' : arm
}
function modeLabel(mode: string): string {
  return mode === 'funnel' ? '漏斗模式' : mode === 'capability' ? '能力模式' : mode
}
/** 层开关人话：缺失/未记录 → 「未记录」，不谎报为关 */
function layerOnFlag(v?: boolean): string {
  return v == null ? '未记录' : v ? '开' : '关'
}
/** 人话报告标签：基准名/子集 · 句数 · 臂 · 模式——历史列表 / 对比下拉 / 报告标题统一使用 */
function reportLabel(
  r: { benchmark: string; split?: string | null; arm: string; mode: string; n_sentences?: number },
): string {
  const bm = BENCHMARKS.find((b) => b.id === r.benchmark)
  const bench = bm ? bm.name.split('（')[0] : r.benchmark
  const sp = r.split ? ` / ${r.split}` : ''
  const n = r.n_sentences != null ? ` · ${r.n_sentences} 句` : ''
  return `${bench}${sp}${n} · ${armLabel(r.arm)} · ${modeLabel(r.mode)}`
}

/** 结论标签：按「一字不差改对率」粗分（仅口头参考；正式结论看 Fβ 趋势与 A/B 对比） */
const digestVerdict = computed(() => {
  const r = report.value?.overall.r_strict
  if (r == null) return null
  if (r >= 0.8) return { tone: 'ok' as const, text: '整体不错' }
  if (r >= 0.5) return { tone: 'warn' as const, text: '还有提升空间' }
  return { tone: 'danger' as const, text: '需要重点调优' }
})

/** 白话报告解读：由报告数据生成三行——总体成绩 / LLM 成本 / 层级功劳；只陈事实不发明阈值 */
const reportDigest = computed<string[]>(() => {
  const r = report.value
  if (!r) return []
  const lines: string[] = []
  const o = r.overall
  const bm = BENCHMARKS.find((b) => b.id === r.benchmark)
  const bench = bm ? bm.name.split('（')[0] : r.benchmark
  if (o.r_strict != null && o.p_strict != null) {
    let s = `用「${bench}」考了 ${r.n_sentences} 句，标准答案里共有 ${r.n_gold_edits} 处修改。`
    s += `系统把其中 ${pct(o.r_strict)} 改到与标准答案一字不差；`
    s += `系统改出的内容里 ${pct(o.p_strict)} 是真修改`
    if (o.fp_overlap) s += `，另有 ${o.fp_overlap} 处「标准答案没错却多改了」的误报`
    lines.push(s + '。')
  }
  if (r.funnel) {
    let s = `成本视角：只有 ${pct(r.funnel.llm_reach)} 的句子最终惊动了大模型`
    if (r.funnel.llm_calls != null) s += `（共 ${r.funnel.llm_calls} 次调用）`
    s += '；其余句子靠规则 / 知识层就地解决，几乎零成本。'
    lines.push(s)
  }
  const contribs = LAYER_ORDER.flatMap((k) => {
    const st = r.layers[k]
    return st && st.recall_share > 0 ? [{ name: LAYER_NAMES[k] ?? k, share: st.recall_share }] : []
  })
    .sort((a, b) => b.share - a.share)
    .slice(0, 3)
  if (contribs.length) {
    lines.push(
      `功劳分配：${contribs.map((c) => `${c.name} ${pct(c.share)}`).join('、')}——份额 = 该层「最先改对」的修改占比，排前的是主力。`,
    )
  }
  return lines
})

const diffRows = computed(() => {
  if (!reportA.value || !reportB.value) return []
  const a = reportA.value.overall
  const b = reportB.value.overall
  const num = (v: unknown) => (typeof v === 'number' ? v : 0)
  return [
    { label: 'Fβ（严格）', a: num(a.f_beta), b: num(b.f_beta), delta: num(b.f_beta) - num(a.f_beta) },
    { label: 'P（严格）', a: num(a.p_strict), b: num(b.p_strict), delta: num(b.p_strict) - num(a.p_strict) },
    { label: 'R（严格）', a: num(a.r_strict), b: num(b.r_strict), delta: num(b.r_strict) - num(a.r_strict) },
    { label: 'R（重叠）', a: num(a.r_overlap), b: num(b.r_overlap), delta: num(b.r_overlap) - num(a.r_overlap) },
    { label: 'FP（重叠）', a: num(a.fp_overlap), b: num(b.fp_overlap), delta: num(b.fp_overlap) - num(a.fp_overlap) },
    { label: '句级门控 F1', a: num(a.gate?.f1), b: num(b.gate?.f1), delta: num(b.gate?.f1) - num(a.gate?.f1) },
  ]
})

onMounted(async () => {
  await probeService()
  if (!serviceDown.value) {
    void loadReports()
    void loadOfflineRuns()
    void loadProviders()
  }
  try {
    const s = await api.getSettings()
    models.value = (s.models ?? []).map((m) => ({ id: m.id, name: m.name }))
  } catch {
    /* 模型列表不可用时仅「当前设置」臂可用 */
  }
})

onBeforeUnmount(() => {
  pollAborted = true
  if (pollTimer) window.clearTimeout(pollTimer)
})

// ─────────────────────── 原语绑定辅助（纯展示层，不改作业逻辑） ───────────────────────

const asStr = (v: string | number): string => String(v)

const BENCHMARK_OPTIONS = BENCHMARKS.map((b) => ({ value: b.id, label: b.name }))
const MODE_OPTIONS: { value: 'capability' | 'funnel'; label: string }[] = [
  { value: 'capability', label: '能力（强制 LLM）' },
  { value: 'funnel', label: '漏斗（自然级联）' },
]
const armSelectOptions = computed(() => armOptions.value.map((a) => ({ value: a.id, label: a.name })))
const splitOptions = computed(() => [
  { value: '', label: '全部' },
  ...currentBm.value.splits.map((s) => ({ value: s, label: s })),
])
const compareOptions = computed(() =>
  reports.value.map((r) => ({ value: r.id, label: reportLabel(r) })),
)

function setSplit(v: string | number) {
  form.value.split = v === '' ? null : String(v)
}
function setSubset(e: Event) {
  const v = (e.target as HTMLInputElement).value
  form.value.subset = v === '' ? null : Number(v)
}

function jobStatusTone(status: string): 'ok' | 'warn' | 'danger' {
  return status === 'done' ? 'ok' : status === 'error' ? 'danger' : 'warn'
}
function jobStatusLabel(status: string): string {
  return status === 'done' ? '完成' : status === 'error' ? '失败' : status === 'running' ? '运行中' : '排队中'
}

// ─────────────────────── LTable 列定义 ───────────────────────

type LayerView = { name: string } & EvalLayerStats

type EvalFunnelStep = EvalReport['funnel']['cumulative'][number]

const layerCols: LColumn<LayerView>[] = [
  { key: 'name', label: '层', width: '110px' },
  { key: 'n_pred', label: '预测', width: '70px', align: 'right' },
  { key: 'tp_strict', label: 'TP 严格', width: '80px', align: 'right' },
  { key: 'p_strict', label: 'P', width: '70px', align: 'right' },
  { key: 'r_strict', label: 'R', width: '70px', align: 'right' },
  { key: 'f_beta', label: 'Fβ', width: '80px', align: 'right' },
  { key: 'recall_share', label: '召回份额', width: '90px', align: 'right' },
  { key: 'fp_overlap', label: 'FP 重叠', width: '80px', align: 'right' },
  { key: 'gate', label: '门控 F1', width: '80px', align: 'right' },
]

const funnelCumCols: LColumn<EvalFunnelStep>[] = [
  { key: 'prefix', label: '级联前缀' },
  { key: 'resolved', label: '解决 gold 编辑', width: '140px', align: 'right' },
  { key: 'rate', label: '累计解决率', width: '120px', align: 'right' },
]

/** 臂/模式/句数并入人话报告名（reportLabel），列面只留时间 + 关键分数 */
const reportCols: LColumn<EvalReportSummary>[] = [
  { key: 'id', label: '报告', width: '34%' },
  { key: 'ts', label: '时间', width: '130px' },
  { key: 'f_beta', label: 'Fβ', width: '80px', align: 'right' },
  { key: 'p_strict', label: 'P', width: '70px', align: 'right' },
  { key: 'r_strict', label: 'R', width: '70px', align: 'right' },
  { key: 'llm_reach', label: 'LLM 触达', width: '90px', align: 'right' },
]

const diffCols: LColumn<{ label: string; a: number; b: number; delta: number }>[] = [
  { key: 'label', label: '指标' },
  { key: 'a', label: 'A', align: 'right' },
  { key: 'b', label: 'B', align: 'right' },
  { key: 'delta', label: 'Δ（B−A）', width: '120px', align: 'right' },
]

const offlineCols: LColumn<OfflineRunRow>[] = [
  { key: 'orun_id', label: '任务包' },
  { key: 'n_samples', label: '句数', width: '70px', align: 'right' },
  { key: 'exported_at', label: '导出时间', width: '160px' },
  { key: 'vendors', label: '已回收厂商（提案/降级/无署名）' },
  { key: 'ops', label: '操作', width: '180px' },
]
</script>

<template>
  <div class="eval-center">
    <!-- 视图头：标题 + 持久 tab 栏（三 tab 工作台） -->
    <div class="eval-head">
      <div>
        <div class="eval-title">测评中心</div>
        <div class="eval-sub">检测 → 反思 → 训练 → 测试 闭环的「测试」环节</div>
      </div>
      <div class="eval-tabs" role="tablist">
        <button
          type="button"
          class="eval-tab"
          :class="{ on: activeTab === 'eval' }"
          @click="activeTab = 'eval'"
        >
          发起评测
        </button>
        <button
          type="button"
          class="eval-tab"
          :class="{ on: activeTab === 'reports' }"
          @click="activeTab = 'reports'"
        >
          历史报告
        </button>
        <button
          type="button"
          class="eval-tab"
          :class="{ on: activeTab === 'offline' }"
          @click="activeTab = 'offline'"
        >
          厂商评测
        </button>
      </div>
    </div>

    <!-- X01 测评服务未运行（条件型中断，顶部横幅） -->
    <div v-if="serviceDown" class="eval-banner danger" data-id="svc-banner">
      <b>测评服务未运行</b>
      <p>测评服务（eval_server :4807）不可达，报告与台账拉不到。确认服务已启动后点「重试」。</p>
      <div class="banner-actions">
        <LButton size="sm" variant="primary" @click="retryService">重试</LButton>
      </div>
    </div>

    <!-- ══════════════════════ 发起评测 tab ══════════════════════ -->
    <div v-show="activeTab === 'eval'">
      <!-- E03 评测报告（report 存在时优先） -->
      <LSection v-if="report" :title="`报告：${reportLabel(report)}`" :desc="reportDesc">
        <template #actions>
          <LTag v-if="report.ablation">
            消融 {{ Object.entries(report.ablation).filter(([, v]) => v === false).map(([k]) => k).join('+') }}
          </LTag>
          <LTag v-if="report.dataset?.provider_contamination === 'possible'" tone="warn">
            污染不可排除
          </LTag>
          <LTag v-if="report.provider_gaps?.count" tone="warn">缺口 {{ report.provider_gaps.count }} 句</LTag>
          <LTag v-if="report.smoke_only" title="这份报告只跑了冒烟子集（未跑全量）">仅冒烟</LTag>
        </template>

        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="resetToStart">‹ 返回发起评测</LButton>
        </div>

        <div class="digest">
          <div class="digest-head">
            <b>这份报告在说什么</b>
            <LTag
              v-if="digestVerdict"
              :tone="digestVerdict.tone"
              title="按「一字不差改对率」粗分：≥80% 不错 / ≥50% 一般 / 以下需调优（仅口头参考；正式结论看 Fβ 趋势与 A/B 对比）"
            >
              {{ digestVerdict.text }}
            </LTag>
          </div>
          <p v-for="(line, i) in reportDigest" :key="i" class="digest-line">{{ line }}</p>
        </div>

        <!-- V04 场景注记：A 实调摘要 / B 回收质量（只用报告与台账现有字段） -->
        <div v-if="providerReportNote" class="digest">
          <div class="digest-head">
            <b>外部端点实调摘要</b>
            <LTag tone="accent" title="场景 A：厂商给 API，逐句实调">场景 A · 实调</LTag>
          </div>
          <p class="digest-line">
            本报告来自端点 {{ providerReportNote.identity }} 实调（臂 {{ providerReportNote.armName }}）。{{
              providerReportNote.latency
            }}
          </p>
        </div>
        <div v-else-if="offlineReportNote" class="digest">
          <div class="digest-head">
            <b>文件臂 · 回收质量</b>
            <LTag title="场景 B：厂商只收文件，零实调">场景 B · 文件臂</LTag>
          </div>
          <p class="digest-line">
            本报告给 {{ offlineReportNote.vendor }} 的文件臂打分。台账显示本批回收：提案
            {{ offlineReportNote.n_proposals }} 条 · 段落级降级 {{ offlineReportNote.downgraded }} · 无署名
            {{ offlineReportNote.unattributed }}——降级与无署名越多，归因越粗。
          </p>
        </div>

        <div class="overall-row">
          <div class="metric" title="综合分 0~1（越高越好）：兼顾「改得多」和「改得准」；β 越小越看重准"><span class="k">F{{ report.beta }}（严格）</span><span class="v">{{ report.overall.f_beta?.toFixed(3) }}</span></div>
          <div class="metric" title="系统改出来的内容里，和标准答案完全一致的比例——越低说明「瞎改」越多"><span class="k">P（严格）</span><span class="v">{{ report.overall.p_strict?.toFixed(3) }}</span></div>
          <div class="metric" title="标准答案里的修改，被系统一字不差改对的比例——即「全对率」"><span class="k">R（严格）</span><span class="v">{{ report.overall.r_strict?.toFixed(3) }}</span></div>
          <div class="metric" title="宽口径召回：位置沾边就算命中（含部分改对）"><span class="k">R（重叠）</span><span class="v">{{ report.overall.r_overlap?.toFixed(3) }}</span></div>
          <div class="metric" title="标准答案没错、系统却多改出来的处数（误报，宽口径）"><span class="k">FP（重叠）</span><span class="v">{{ report.overall.fp_overlap }}</span></div>
          <div class="metric" title="以「整句」为单位：这句话被改好到什么程度的综合分"><span class="k">句级门控 F1</span><span class="v">{{ report.overall.gate.f1?.toFixed(3) }}</span></div>
          <div v-if="report.funnel" class="metric" title="有多少比例的句子最终惊动了大模型（其余句子规则 / 知识层就解决了，成本更低）"><span class="k">LLM 触达</span><span class="v">{{ pct(report.funnel.llm_reach) }}</span></div>
          <div v-if="report.funnel?.llm_calls != null" class="metric" title="大模型调用总次数与每百句平均（成本参考）"><span class="k">LLM 调用</span><span class="v">{{ report.funnel.llm_calls }} 次（{{ report.funnel.llm_calls_per_100 }} / 百句）</span></div>
          <div v-if="report.provider?.latency_ms_p95 != null" class="metric" title="外部端点调用的 95 分位延迟"><span class="k">端点 p95</span><span class="v">{{ report.provider.latency_ms_p95 }}ms</span></div>
        </div>

        <h4 class="sec-t" title="每一处标准答案的修改，按级联序归给「最先改对它」的那一层——召回份额 = 该层的功劳占比">
          层级归因（召回份额 = 该层「最先改对」的修改占比）
        </h4>
        <LTable :columns="layerCols" :rows="layerRows" row-key="name" compact>
          <template #col-p_strict="{ row }">{{ fmtNum(row.p_strict) }}</template>
          <template #col-r_strict="{ row }">{{ fmtNum(row.r_strict) }}</template>
          <template #col-f_beta="{ row }"><b>{{ fmtNum(row.f_beta) }}</b></template>
          <template #col-recall_share="{ row }">{{ pct(row.recall_share) }}</template>
          <template #col-gate="{ row }">{{ fmtNum(row.gate.f1) }}</template>
        </LTable>

        <template v-if="report.funnel && report.funnel.cumulative.length">
          <h4
            class="sec-t"
            title="级联视角：规则先改 → 改不动的交给下一层；此表看「到某一层为止累计改对多少」"
          >
            漏斗（到每一层为止的累计解决率；LLM 触达率 {{ pct(report.funnel.llm_reach) }}，平均 {{ report.funnel.avg_llm_ms }}ms）
          </h4>
          <LTable :columns="funnelCumCols" :rows="report.funnel.cumulative" compact>
            <template #col-rate="{ row }">{{ pct(row.rate) }}</template>
          </LTable>
        </template>

        <div class="eval-actions report-actions">
          <LButton variant="ghost" @click="resetToStart">再考一次</LButton>
          <LButton @click="gotoReportsList">查看历史报告</LButton>
          <LButton @click="startCompareFromReport">发起 A/B 对比</LButton>
        </div>
      </LSection>

      <!-- X02 评测失败（job error 且无报告） -->
      <LSection
        v-else-if="job && job.status === 'error'"
        title="评测失败"
        desc="点「重试」按当前表单重跑，或返回发起页调整配置。"
      >
        <div class="eval-banner danger" data-id="job-err">
          <b>评测失败</b>
          <p>{{ job.error || '评测失败' }}</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" :loading="running" @click="startRun">重试</LButton>
            <LButton size="sm" variant="ghost" @click="job = null">返回发起</LButton>
          </div>
        </div>
      </LSection>

      <!-- E02 任务进度（job 存在且无报告 / 非错误） -->
      <LSection v-else-if="job" title="任务进度">
        <template #actions>
          <LTag :tone="jobStatusTone(job.status)">{{ jobStatusLabel(job.status) }}</LTag>
        </template>
        <LProgress :value="job.progress.total ? job.progress.done / job.progress.total : 0" />
        <p class="job-meta">
          {{ job.progress.done }} / {{ job.progress.total }} 句
          <template v-if="job.progress.phase">
            · {{ job.progress.phase === 'smoke' ? '冒烟阶段' : '全量阶段' }}
          </template>
          <template v-if="job.config">
            · 应考配置：{{ armLabel(job.config.provider?.arm_name ?? job.config.llm_model_id ?? '当前设置') }}
            <template v-if="job.config.provider">
              · 指纹 {{ job.config.provider.fingerprint }}
            </template>
            · 决策层{{ layerOnFlag(job.config.decision_enabled) }} · L3 层{{ layerOnFlag(job.config.l3_enabled) }}
          </template>
        </p>
        <p v-if="job.error" class="job-err">{{ job.error }}</p>
        <p v-if="job.warnings?.length" class="job-err">{{ job.warnings.join('；') }}</p>
      </LSection>

      <!-- E01 自定义评测表单（渐进披露） -->
      <LSection
        v-else-if="evalAdvanced"
        title="自定义评测"
        desc="改完点「开始评测」；不确定的项保持默认即可，悬停标签看解释。"
      >
        <div class="back-row">
          <LButton
            v-if="vendorEntry"
            variant="ghost"
            size="sm"
            title="放弃本次厂商臂预勾选，回到厂商列表"
            @click="cancelVendorEntry"
            >‹ 取消，返回厂商列表</LButton
          >
          <LButton variant="ghost" size="sm" @click="evalAdvanced = false">‹ 返回发起评测</LButton>
        </div>

        <div class="field">
          <label
            class="field-label"
            title="用哪套标准试题来考纠错系统。MuCGEC / CSCD 是中文纠错常用基准集；名字里的 F0.5 / F1 是计分口径——β 越小越看重「改得准」而非「改得多」"
            >基准</label
          >
          <LSelect
            class="field-select"
            :model-value="form.benchmark"
            :options="BENCHMARK_OPTIONS"
            @update:model-value="form.benchmark = asStr($event)"
          />
        </div>
        <div v-if="currentBm.splits.length > 1" class="field">
          <label class="field-label" title="同一基准下的不同分卷（如法律 / 医疗领域）；不确定就保持「全部」">子集</label>
          <LSelect
            class="field-select"
            :model-value="form.split ?? ''"
            :options="splitOptions"
            @update:model-value="setSplit"
          />
        </div>
        <div class="field">
          <label class="field-label" title="先少测一部分快速出结果（冒烟）；留空 = 全部测完，更准但更慢">句数（空 = 全量）</label>
          <input
            class="l-input field-select"
            type="number"
            min="0"
            max="100000"
            step="100"
            placeholder="全量"
            :value="form.subset ?? ''"
            @input="setSubset"
          />
        </div>
        <div class="field">
          <label class="field-label" title="用哪套配置应考：「当前设置」= 你正在用的纠错配置；选其他模型 = 换成它再考一次，用来对比">纠错模型臂</label>
          <LSelect
            class="field-select"
            :model-value="form.arm ?? ''"
            :options="armSelectOptions"
            @update:model-value="form.arm = asStr($event)"
          />
        </div>
        <div class="field">
          <span class="field-label" title="先拿少量句子试跑，通过再全量（省时间与钱）；同批次内锁定，改策略 = 新批次">冒烟策略（同批次锁定；改策略 = 新批次）</span>
          <LSegmented v-model="smokePolicy" :options="SMOKE_POLICY_OPTIONS" :disabled="running" />
        </div>
        <div class="field">
          <span class="field-label">外部端点臂（provider；多选 = 同批多臂串行）</span>
          <p v-if="!providers.length" class="hint">暂无外部端点（可在进化中心 →「端点管理」添加）</p>
          <div v-else class="field-row" style="flex-wrap: wrap; gap: 6px">
            <LCheckbox
              v-for="ep in providers"
              :key="ep.id"
              :model-value="providerSel.includes(ep.arm_name)"
              :disabled="!ep.enabled || running"
              :label="ep.enabled ? ep.arm_name : `${ep.arm_name}（已下线）`"
              @update:model-value="toggleProviderArm(ep.arm_name, Boolean($event))"
            />
          </div>
          <p v-if="providerReuseHint" class="hint">{{ providerReuseHint }}</p>
        </div>
        <div class="field">
          <span class="field-label">模式</span>
          <LSegmented
            :model-value="form.mode ?? 'funnel'"
            :options="MODE_OPTIONS"
            @update:model-value="form.mode = $event"
          />
          <p class="hint">
            漏斗 = 真实使用路径（规则先行，LLM 只兜底疑难句，省钱）；能力 = 每句强制过 LLM（测能力上限，更贵）。
          </p>
        </div>
        <div class="field">
          <span class="field-label" title="把某一层关掉再考一次，分数掉多少 = 这层平时干了多少活">消融（临时关闭某层，测边际贡献）</span>
          <div class="field-row">
            <LCheckbox v-model="ablDecision" label="关闭决策层" />
            <LCheckbox v-model="ablL3" label="关闭 L3 层" />
            <LCheckbox v-model="ablKnowledge" label="关闭知识层" />
          </div>
          <p class="hint">把某一层关掉再考一次，分数掉多少 = 这层平时干了多少活。</p>
        </div>
        <div class="field-row">
          <LCheckbox
            :model-value="form.fresh === true"
            label="忽略缓存，全部重算（fresh）"
            title="不复用上次的逐句结果、全部重新计算——改了配置后想确保是新结果时用"
            @update:model-value="form.fresh = Boolean($event)"
          />
        </div>
        <div v-if="providerSel.length" class="field-row">
          <LCheckbox
            :model-value="providerApproved"
            label="授权：本批实调外部端点（外部服务，按量计费）"
            :disabled="providerApproved || running"
            @update:model-value="providerApproved = Boolean($event)"
          />
          <LTag v-if="providerApproved" tone="ok">已批准</LTag>
        </div>

        <div class="eval-actions">
          <LButton
            variant="primary"
            :loading="running"
            :disabled="providerSel.length > 0 && !providerApproved"
            :title="
              providerSel.length > 0 && !providerApproved
                ? '含外部端点臂：需先勾选实调授权'
                : undefined
            "
            @click="startRun"
          >
            {{ running ? '评测中…' : '开始评测' }}
          </LButton>
          <LButton variant="ghost" @click="evalAdvanced = false">收起</LButton>
        </div>
      </LSection>

      <!-- E00 发起评测 · 默认视图（入口） -->
      <div v-else>
        <LSection
          title="发起评测"
          desc="检测 → 反思 → 训练 → 测试 闭环的「测试」环节（反思 / 训练 / 贡献与轮次在进化中心）"
        >
          <p class="hint first-hint">
            第一次用？点「一键默认评测」即可——系统拿 200 句常用基准题自动考一遍，
            几分钟后出报告，报告顶部有白话解读。
          </p>
          <div class="eval-actions">
            <LButton
              variant="primary"
              :loading="running"
              :disabled="running"
              title="以默认参数跑一次：MuCGEC dev · 当前设置 · 漏斗模式 · 200 句（首次使用推荐）"
              @click="startDefaultRun"
            >
              {{ running ? '评测中…' : '一键默认评测' }}
            </LButton>
            <LButton variant="ghost" :disabled="running" @click="openCustomForm">
              自定义评测（臂 / 模式 / 消融 / 端点…）
            </LButton>
          </div>
        </LSection>

        <LSection v-if="latestReport" title="最近报告" desc="最近一次评测的速览；点报告名看完整成绩。">
          <div class="latest-row">
            <LButton
              variant="ghost"
              size="sm"
              :title="`${latestReport.id}（点击查看）`"
              @click="openLatestReport"
            >
              {{ reportLabel(latestReport) }}
            </LButton>
            <LTag
              v-if="latestVerdict"
              :tone="latestVerdict.tone"
              title="按「一字不差改对率」粗分：≥80% 不错（仅口头参考）"
            >
              {{ latestVerdict.text }}
            </LTag>
            <span class="hint">{{ formatWhen(latestReport.ts) }}</span>
          </div>
        </LSection>
      </div>
    </div>

    <!-- ══════════════════════ 历史报告 tab ══════════════════════ -->
    <div v-show="activeTab === 'reports'">
      <!-- R02 A/B 对比 -->
      <LSection
        v-if="reportsView === 'compare' && reportA && reportB"
        :title="`A/B 对比（${armLabel(reportA.arm)} vs ${armLabel(reportB.arm)}）`"
        desc="两份报告并排对比；Δ = B − A，正值表示 B 更好。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="reportsView = 'list'">‹ 返回历史报告</LButton>
        </div>
        <LTable :columns="diffCols" :rows="diffRows" compact>
          <template #col-a="{ row }">{{ row.a.toFixed(3) }}</template>
          <template #col-b="{ row }">{{ row.b.toFixed(3) }}</template>
          <template #col-delta="{ row }">
            <b :class="row.delta >= 0 ? 'delta-up' : 'delta-down'">{{ row.delta >= 0 ? '+' : '' }}{{ row.delta.toFixed(3) }}</b>
          </template>
        </LTable>
      </LSection>

      <!-- R03 provider 矩阵（C03） -->
      <LSection
        v-else-if="reportsView === 'matrix' && matrixEntries.length"
        title="provider 矩阵（C03）"
        desc="同一套题、同 gold 指纹下每臂最新报告并排；增量列 = 相对 current 基线多召回 / 多误报（C03 契约门）。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="reportsView = 'list'">‹ 返回历史报告</LButton>
        </div>
        <LTable :columns="matrixCols" :rows="matrixEntries" row-key="id" compact>
          <template #col-f_beta="{ row }">{{ fmtNum(row.f_beta) }}</template>
          <template #col-incremental_recall="{ row }">{{
            row.baseline ? '—' : row.incremental_recall == null ? '—' : pct(row.incremental_recall)
          }}</template>
          <template #col-incremental_fp="{ row }">{{
            row.baseline || row.incremental_fp == null ? '—' : row.incremental_fp
          }}</template>
          <template #col-latency_ms_p95="{ row }">{{
            row.latency_ms_p95 == null ? '—' : `${row.latency_ms_p95}ms`
          }}</template>
          <template #col-consistency="{ row }">{{
            row.baseline || row.consistency == null ? '—' : pct(row.consistency)
          }}</template>
          <template #col-note="{ row }">
            <LTag v-if="row.baseline" tone="accent">基线</LTag>
            <LTag v-if="row.contamination === 'possible'" tone="warn">污染不可排除</LTag>
            <LTag v-if="row.smoke_only">仅冒烟</LTag>
          </template>
        </LTable>
      </LSection>

      <!-- R01 历史报告列表 -->
      <LSection v-else title="历史报告" desc="点报告名查看成绩；选两份可 A/B 对比。">
        <p v-if="reportsLoading" class="hint">加载中…</p>
        <LEmpty
          v-else-if="!reports.length && !serviceDown"
          text="还没有历史报告"
          hint="发起一次评测后，报告会出现在这里（顶部带白话解读）。"
        >
          <template #action>
            <LButton variant="primary" @click="resetToStart">去发起评测</LButton>
          </template>
        </LEmpty>
        <LTable v-else :columns="reportCols" :rows="reports" row-key="id" compact>
          <template #col-id="{ row }">
            <LButton variant="ghost" size="sm" :title="`${row.id}（点击查看）`" @click="gotoReport(row.id)">
              {{ reportLabel(row) }}
            </LButton>
          </template>
          <template #col-ts="{ row }"><span class="hint">{{ formatWhen(row.ts) }}</span></template>
          <template #col-f_beta="{ row }">{{ row.f_beta?.toFixed(3) ?? '—' }}</template>
          <template #col-p_strict="{ row }">{{ row.p_strict?.toFixed(3) ?? '—' }}</template>
          <template #col-r_strict="{ row }">{{ row.r_strict?.toFixed(3) ?? '—' }}</template>
          <template #col-llm_reach="{ row }">{{ pct(row.llm_reach) }}</template>
        </LTable>
        <div v-if="reports.length" class="compare-row">
          <LSelect
            class="compare-select"
            :model-value="compareA"
            :options="compareOptions"
            @update:model-value="compareA = asStr($event)"
          />
          <LSelect
            class="compare-select"
            :model-value="compareB"
            :options="compareOptions"
            @update:model-value="compareB = asStr($event)"
          />
          <LButton size="sm" :disabled="!compareA || !compareB" @click="openCompare">对比</LButton>
          <LButton
            size="sm"
            :loading="matrixLoading"
            title="当前基准、同 gold 指纹（E5 门）下每臂最新报告并排；provider 臂附增量召回/增量 FP/一致率/p95"
            @click="openMatrix"
          >
            provider 矩阵（C03）
          </LButton>
        </div>
      </LSection>
    </div>

    <!-- ══════════════════════ 厂商评测 tab（vendor-eval-scenarios） ══════════════════════ -->
    <div v-show="activeTab === 'offline'">
      <!-- V00 场景选择（hub：这家厂商怎么交卷？A 实调 / B 文件臂） -->
      <div v-if="offlineView === 'hub'" class="scen-hub">
        <div class="eval-banner info" data-id="scen-intro">
          <b>这家厂商怎么交卷？</b>
          <p>
            评测前先分清两种对接方式——<b>场景 A</b>：厂商给 API，LangFixer 逐句实调；<b>场景 B</b>：厂商只收文件，导出任务包、收 Word
            修订/批注回来解析。拿不准就问一句：「能不能逐句调用？」
          </p>
        </div>

        <div class="scen-grid">
          <!-- 场景 A：厂商有 API · 实调臂 -->
          <div class="scen-card a">
            <div class="scen-head">
              <span class="scen-letter">A</span>
              <span class="scen-title">厂商有 API · 已接入</span>
              <LTag tone="accent" title="实调臂：eval_server 逐句 HTTP 调用">实调</LTag>
            </div>
            <p class="scen-desc">
              端点登记进「端点管理」后，评测按句实调厂商接口（按量计费）。报告含端点延迟等实调摘要——「接进来之后」到底多赚多少。
            </p>
            <ol class="scen-steps">
              <li>登记端点：URL / API Key / appId（蜜度 OAuth2 · 方正 · 自定义 REST 三种身份模板）</li>
              <li>E6 探测：样例句实调一次，类型映射 + 响应解析通过才放行</li>
              <li>上线可评：臂名 <code>provider:&lt;身份&gt;[@实例]</code>，首跑禁缓存</li>
            </ol>
            <div class="scen-status">
              <span class="lbl">已接入</span>
              <LTag
                v-for="ep in providers"
                :key="ep.id"
                :tone="vendorEvaluable(ep) ? 'ok' : 'warn'"
                :title="vendorTagTitle(ep)"
              >
                {{ ep.arm_name }}
              </LTag>
              <span class="lbl">{{ providers.length }} 个端点 · {{ vendorEvaluableCount }} 个可评测</span>
            </div>
            <div class="scen-actions">
              <LButton variant="primary" @click="offlineView = 'vendors'">评测已接入厂商</LButton>
              <LButton @click="offlineView = 'guide'">接入新厂商</LButton>
            </div>
          </div>

          <!-- 场景 B：厂商没有 API · 文件臂 -->
          <div class="scen-card b">
            <div class="scen-head">
              <span class="scen-letter">B</span>
              <span class="scen-title">厂商没有 API · 文件交付</span>
              <LTag title="文件臂：零实调，回收物即原始输出">文件臂 · 零实调</LTag>
            </div>
            <p class="scen-desc">
              不提供 API 的审校产品（如 QKCLAW：网页传 .docx，交带修订与批注的 Word）。一条臂不走 HTTP，走四步；回收物即原始输出，之后与在线臂<b>同管道、同报告</b>。
            </p>
            <div class="scen-flow">
              <span class="step">① 导出任务包</span>
              <span class="arr">→</span>
              <span class="step">② 交付厂商</span>
              <span class="arr">→</span>
              <span class="step">③ 回收 .docx</span>
              <span class="arr">→</span>
              <span class="step">④ 解析打分</span>
            </div>
            <p class="hint scen-note">
              task.docx 带样本锚点 + offset 映射封存；解析还原 span，对不上降级段落级并如实标注。
            </p>
            <div class="scen-status">
              <span class="lbl">{{ offlineStats.batches ? '进行中' : '待开始' }}</span>
              <LTag v-if="offlineStats.batches" title="进入文件臂工作台看台账：导出 / 回收 / 跑臂">
                {{ offlineStats.batches }} 个任务包批次 · {{ offlineStats.vendors }} 家已回收（{{
                  offlineStats.proposals
                }}
                提案）
              </LTag>
              <LTag v-else>还没有任务包批次</LTag>
            </div>
            <div class="scen-actions">
              <LButton variant="primary" @click="offlineView = 'ledger'">进入文件臂工作台</LButton>
            </div>
          </div>
        </div>

        <p class="hint scen-note">
          两种场景的报告在「进度与报告」屏汇合——同一打分管道，同表可比；A 附端点实调摘要（延迟），B 附回收质量指标（提案/降级/无署名）。
        </p>
      </div>

      <!-- V01 已接入端点列表（vendors：场景 A 工作台） -->
      <LSection
        v-else-if="offlineView === 'vendors'"
        title="已接入端点（场景 A 工作台）"
        desc="行内「评测」= 切到发起评测 tab，臂已预勾选；端点配置 / 密钥 / 探测在进化中心「端点管理」维护。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>

        <!-- X07 屏内解释横幅（状态列「查看」展开） -->
        <div v-if="blockedRow" class="eval-banner warn" data-id="vendor-blocked">
          <b>{{ blockedRow.ep.arm_name }} 暂不可评测 · {{ blockedRow.statusText }}</b>
          <p>{{ blockedRow.explain }}</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" title="去端点管理核对配置 → 重新探测" @click="offlineView = 'guide'">
              去修复 · 重新探测
            </LButton>
            <LButton size="sm" variant="ghost" @click="dismissBlocked">取消</LButton>
          </div>
          <p class="hint">等不及修复？这家厂商若只收文件，可返回场景选择走场景 B 文件臂先评起来（解析稳定后再回来接 API）。</p>
        </div>

        <LEmpty
          v-if="!providers.length"
          text="还没有接入任何厂商端点"
          hint="场景 A 需要先在进化中心「端点管理」登记端点并通过 E6 探测。看「接入指引」走四步；如果厂商根本不给 API，返回场景选择走文件臂（场景 B）也一样能评。"
        >
          <template #action>
            <LButton variant="primary" @click="offlineView = 'guide'">看接入指引</LButton>
            <LButton variant="ghost" @click="gotoVendorHub">返回场景选择</LButton>
          </template>
        </LEmpty>
        <LTable v-else :columns="vendorCols" :rows="vendorRows" row-key="id" compact>
          <template #col-arm="{ row }">
            <code>{{ row.ep.arm_name }}</code>
            <p class="hint cell-note">{{ row.ep.identity }}{{ row.ep.app_id ? ` · app ${row.ep.app_id}` : '' }}</p>
          </template>
          <template #col-status="{ row }">
            <div class="vendor-status-cell">
              <LTag :tone="row.tone" :title="vendorTagTitle(row.ep)">{{ row.statusText }}</LTag>
              <LButton
                v-if="row.status !== 'ok'"
                variant="ghost"
                size="sm"
                title="看原因与修复入口"
                @click="showBlocked(row.ep)"
              >
                查看
              </LButton>
            </div>
          </template>
          <template #col-fingerprint="{ row }">
            <code>{{ row.ep.fingerprint }}</code>
            <p class="hint cell-note">配置变更即变（缓存键成员）</p>
          </template>
          <template #col-latest="{ row }">
            <LButton
              v-if="row.latestReport"
              variant="ghost"
              size="sm"
              :title="`${row.latestReport.id}（点击查看）`"
              @click="gotoReport(row.latestReport.id)"
            >
              {{ formatWhen(row.latestReport.ts) }}
            </LButton>
            <span v-else class="hint">—</span>
          </template>
          <template #col-ops="{ row }">
            <LButton
              size="sm"
              :disabled="row.status !== 'ok' || running"
              :title="
                row.status === 'ok'
                  ? '切到发起评测 tab：臂已预勾选，勾实调授权后开跑'
                  : `暂不可评测（${row.statusText}），点状态列「查看」看原因`
              "
              @click="evalProviderArm(row.ep.arm_name)"
            >
              评测
            </LButton>
          </template>
        </LTable>
        <div class="vendor-foot">
          <span class="hint">横向比较：多家厂商 / 与本地臂同基准同 gold 指纹并排 → 历史报告 tab「provider 矩阵」。</span>
          <LButton variant="ghost" size="sm" title="跳进化中心 · 端点管理 tab" @click="openEndpointAdmin">
            看端点管理
          </LButton>
        </div>
      </LSection>

      <!-- V02 接入指引（guide：场景 A 四步） -->
      <LSection
        v-else-if="offlineView === 'guide'"
        title="接入一个新厂商（场景 A）"
        desc="四步走完，这家厂商就能作为「实调臂」参加评测。全程在进化中心「端点管理」完成。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>
        <ol class="scen-steps guide-steps">
          <li>
            <b>选身份模板</b> —— 内置三种：蜜度（OAuth2，appSecret 即 Key）/ 方正 / 自定义 REST（兼容层填响应字段路径，字段结构不动）
          </li>
          <li>
            <b>登记端点</b> —— 填请求 URL、API Key、appId（蜜度等 OAuth2 厂商用）、超时与熔断参数；一个身份可开多实例（臂名带
            <code>@实例</code> 后缀）
          </li>
          <li>
            <b>E6 探测</b> —— 发一条样例句实调：HTTP 200 + 业务码成功 + 类型映射可解析 → <code>gate_passed</code> 持久化；不过则按响应体错误定位（鉴权
            / 超时 / 字段路径）
          </li>
          <li>
            <b>上线可评</b> —— 端点 enabled 后，臂 <code>provider:&lt;身份&gt;[@实例]</code> 出现在发起评测表单；新端点首跑禁缓存，同 digest ×
            指纹已跑过给复用提示
          </li>
        </ol>
        <div class="eval-actions">
          <LButton variant="primary" @click="openEndpointAdmin">去端点管理添加</LButton>
          <LButton variant="ghost" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>
        <p class="hint">成本纪律：付费接口按「数据集 digest × 端点配置指纹」记已跑批次；冒烟策略 smoke_then_full 先 24 句试跑再全量。</p>
        <p class="hint">厂商只收文件、不给 API？→ 返回场景选择走场景 B（文件臂），不经过这四步。</p>
      </LSection>

      <!-- O02 交付物回收 -->
      <LSection
        v-if="offlineView === 'ingest'"
        title="回收交付物"
        desc="选厂商回传的批注版 / 修订版 .docx，系统原样封存并解析成统一提案流。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="offlineView = 'ledger'">‹ 返回台账</LButton>
        </div>

        <div v-if="rejectNotice" class="eval-banner warn" data-id="reject-banner">
          <b>回收被拒</b>
          <p>gold 已发新版（digest 不符），拒回收。确认交付物对应旧版，可勾 force 强行回收。</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" @click="forceReingest">force 强行回收</LButton>
            <LButton size="sm" variant="ghost" @click="rejectNotice = false">取消</LButton>
          </div>
        </div>

        <div class="field-row" style="flex-wrap: wrap; gap: 10px; align-items: center">
          <LInput
            v-model="offlineVendor"
            placeholder="回收厂商名（批注署名归因用，缺省 vendor）"
            style="max-width: 260px"
          />
          <LCheckbox
            :model-value="offlineForce"
            label="force（gold 已发新版仍强行回收）"
            @update:model-value="offlineForce = Boolean($event)"
          />
        </div>
        <div class="eval-actions">
          <LButton
            size="sm"
            :loading="offlineIngestBusy"
            :disabled="!offlineIngestTarget"
            title="选厂商回传的 .docx（base64 JSON 上传，原样封存 + 解析落臂缓存）"
            @click="offlineFileEl?.click()"
          >
            选择 .docx 并解析
          </LButton>
          <LButton v-if="offlineLast" size="sm" variant="primary" @click="runIngestedArm(offlineLast.vendor)">
            跑 file:{{ offlineLast.vendor }}
          </LButton>
        </div>
        <p v-if="offlineLast" class="hint">
          上次回收：{{ offlineLast.vendor }} · 提案 {{ offlineLast.n_proposals }} ·
          降级 {{ offlineLast.downgraded }} · 无署名 {{ offlineLast.unattributed }} ·
          锚点窗口 {{ offlineLast.windows }} · 臂 {{ offlineLast.arm }}
        </p>
      </LSection>

      <!-- O03 跑离线臂 -->
      <LSection
        v-else-if="offlineView === 'run'"
        :title="`跑离线臂 file:${runningOfflineVendor || 'vendor'}`"
        desc="与在线臂同一打分管道；离线臂零实调，冒烟策略直接 full。进度自动推进，完成后直接看报告。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="offlineView = 'ledger'">‹ 返回台账</LButton>
        </div>
        <template v-if="job">
          <LProgress :value="job.progress.total ? job.progress.done / job.progress.total : 0" />
          <p class="job-meta">
            {{ job.progress.done }} / {{ job.progress.total }} 句 · 应考配置：file:{{ runningOfflineVendor }}
          </p>
          <p v-if="job.error" class="job-err">{{ job.error }}</p>
        </template>
        <p v-else class="hint">准备发起…</p>
      </LSection>

      <!-- O01 任务包导出与台账（场景 B 工作台） -->
      <LSection
        v-else
        title="离线臂（文件臂）：无 API 厂商回收"
        desc="导出任务包（task.docx）分发厂商 → Word 修订/批注回传 → 此处上传解析 → file:<vendor> 臂打分（零实调，docs/EVAL_PROVIDERS.md §9）"
      >
        <template #actions>
          <LButton
            size="sm"
            :loading="offlineBusy"
            title="用当前选定基准导出 gold 任务包；同批不改，已回收过重导会弹「已跑过」提醒"
            @click="exportOfflinePackage"
          >
            导出任务包（当前基准）
          </LButton>
        </template>

        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>

        <div class="eval-banner info" data-id="o01-scen-banner">
          <b>文件臂 · 场景 B：厂商没有 API</b>
          <p>
            导出任务包（task.docx）分发厂商 → Word 修订 / 批注回传 → 此处回收解析 → <code>file:&lt;厂商&gt;</code> 臂打分。零实调，与在线臂同管道、同报告。
          </p>
        </div>

        <div v-if="dupReminder" class="eval-banner warn" data-id="dup-banner">
          <b>已跑过提醒</b>
          <p>该基准 + digest 已回收过。确认要另开一批，勾「重发=新批」再导出；同批不改。</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" @click="reexportAsNewBatch">重发=新批</LButton>
            <LButton size="sm" variant="ghost" @click="dupReminder = false">取消</LButton>
          </div>
        </div>

        <div class="field-row" style="flex-wrap: wrap; gap: 10px; align-items: center">
          <LInput
            v-model="offlineVendor"
            placeholder="回收厂商名（批注署名归因用，缺省 vendor）"
            style="max-width: 260px"
          />
          <LCheckbox
            :model-value="offlineConfirm"
            label="重发=新批（绕过已跑过提醒）"
            @update:model-value="offlineConfirm = Boolean($event)"
          />
          <LCheckbox
            :model-value="offlineForce"
            label="force（gold 已发新版仍强行回收）"
            @update:model-value="offlineForce = Boolean($event)"
          />
        </div>

        <LTable
          v-if="offlineRunList.length"
          :columns="offlineCols"
          :rows="offlineRunList"
          row-key="orun_id"
          compact
        >
          <template #col-orun_id="{ row }">
            <code>{{ row.orun_id }}</code>
            <p class="hint">
              {{ row.benchmark }}{{ row.split ? ` / ${row.split}` : '' }} ·
              digest {{ digest8(row.digest) }}
            </p>
          </template>
          <template #col-vendors="{ row }">
            <div
              v-for="(v, name) in row.vendors"
              :key="name"
              class="field-row"
              style="gap: 8px; flex-wrap: wrap"
            >
              <LTag>file:{{ name }}</LTag>
              <span class="hint">
                提案 {{ v.n_proposals }} · 降级 {{ v.downgraded }} · 无署名 {{ v.unattributed }}
              </span>
              <LButton size="sm" :disabled="running" @click="runArmFromLedger(row, String(name))">
                跑 file:{{ name }}
              </LButton>
            </div>
            <p v-if="!Object.keys(row.vendors).length" class="hint">待回收（右侧选 .docx）</p>
          </template>
          <template #col-ops="{ row }">
            <LButton
              size="sm"
              :disabled="downloadingPackage"
              title="下载该批次 task.docx 交厂商修订/批注（文件名带基准与批次号）"
              @click="downloadPackage(row.orun_id)"
            >
              下载任务包
            </LButton>
            <LButton
              size="sm"
              title="进回收屏：选厂商回传的批注版/修订版 .docx（base64 上传，原样封存 + 解析落臂缓存）"
              @click="openIngest(row.orun_id)"
            >
              回收 .docx
            </LButton>
          </template>
        </LTable>
        <LEmpty
          v-else
          text="尚无离线任务包"
          hint="选基准后点右上「导出任务包」，台账行内「下载任务包」取 task.docx 交厂商（Word 修订/批注交付），再在此回收"
        />
      </LSection>

      <!-- 隐藏文件选择器：挂在 tab 容器层（v-show 常驻），O01/O02 共用 -->
      <input
        ref="offlineFileEl"
        type="file"
        accept=".docx,application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        style="display: none"
        @change="onOfflineArtifactPicked"
      />
    </div>
  </div>
</template>

<style scoped>
.eval-center {
  padding: var(--space-3) var(--space-4);
}
/* 视图头 + 持久 tab 栏（design-flow: eval-center-redesign 三 tab 工作台） */
.eval-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: var(--space-3);
  margin-bottom: var(--space-3);
  flex-wrap: wrap;
}
.eval-title {
  font-size: var(--fs-xl);
  font-weight: 700;
}
.eval-sub {
  font-size: var(--fs-sm);
  color: var(--text-2);
  margin-top: 2px;
}
.eval-tabs {
  display: inline-flex;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius-md);
  padding: 3px;
  gap: 2px;
}
.eval-tab {
  border: 0;
  background: transparent;
  color: var(--text-2);
  font: var(--fs-ui) var(--font-ui);
  padding: 5px 16px;
  border-radius: var(--radius-ctl);
  cursor: pointer;
}
.eval-tab.on {
  background: var(--surface);
  color: var(--primary);
  font-weight: 600;
  box-shadow: var(--shadow-sm);
}
/* 错误 / 提醒横幅（X01 服务未运行 / X02 评测失败 / X04 已跑过 / X05 拒收） */
.eval-banner {
  border-radius: var(--radius-md);
  padding: var(--space-3) var(--space-4);
  margin-bottom: var(--space-3);
}
.eval-banner.danger {
  background: var(--danger-soft);
  border: 1px solid var(--danger-line);
}
.eval-banner.warn {
  background: var(--warn-soft);
  border: 1px solid var(--warn-line);
}
/* 信息横幅（V00 场景引言 / O01 场景 B 说明） */
.eval-banner.info {
  background: var(--blue-soft);
  border: 1px solid var(--border);
}
.eval-banner.info b {
  color: var(--blue);
}
/* 横幅正文里的行内强调（引言横幅的 场景 A / 场景 B） */
.eval-banner p b {
  display: inline;
  margin: 0;
  font-size: inherit;
}
.eval-banner b {
  display: block;
  margin-bottom: 4px;
  font-size: var(--fs-md);
}
.eval-banner.danger b {
  color: var(--danger-ink);
}
.eval-banner.warn b {
  color: var(--warn-ink);
}
.eval-banner p {
  margin: 0 0 var(--space-2);
  font-size: var(--fs-sm);
  color: var(--text-2);
  line-height: 1.6;
}
.banner-actions {
  display: flex;
  gap: var(--space-2);
}
/* 子视图返回链（多按钮时横排） */
.back-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-bottom: var(--space-3);
}
/* 最近报告速览 */
.latest-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-wrap: wrap;
}
.report-actions {
  margin-top: var(--space-4);
}
/* 测评表单：主操作行 + 高级选项折叠区（T2-2） */
.eval-actions { display: flex; gap: var(--space-2); margin: var(--space-1) 0; }
.eval-advanced { margin-top: var(--space-2); }
/* 表单字段布局 */
.field { margin-bottom: var(--space-3); }
.field-label {
  display: block;
  margin-bottom: var(--space-1);
  font-size: var(--fs-sm);
  color: var(--muted);
}
.field-select { width: 100%; }
.field-row {
  display: flex;
  align-items: center;
  gap: var(--space-3);
}
.hint {
  font-size: var(--fs-sm);
  color: var(--muted);
}
.job-meta {
  margin: var(--space-2) 0 0;
  font-size: var(--fs-ui);
}
.job-err {
  color: var(--danger);
  font-size: var(--fs-ui);
  margin: var(--space-1) 0 0;
  word-break: break-all;
}
.overall-row {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-3);
  margin-bottom: var(--space-3);
}
.metric {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: var(--space-2) var(--space-4);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
  min-width: 90px;
}
.metric .k {
  font-size: var(--fs-sm);
  color: var(--muted);
}
.metric .v {
  font-size: var(--fs-xl);
  font-weight: 700;
}
.sec-t {
  margin: var(--space-4) 0 var(--space-2);
  font-size: var(--fs-md);
}
.compare-row {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  margin-top: var(--space-3);
}
.compare-select { width: 240px; }
.delta-up { color: var(--ok); }
.delta-down { color: var(--danger); }
/* 白话解读卡（报告人性化：结论标签 + 叙述行，全部由报告数据生成） */
.digest {
  padding: var(--space-3);
  margin-bottom: var(--space-3);
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
}
.digest-head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-bottom: var(--space-2);
}
.digest-line {
  margin: var(--space-1) 0;
  font-size: var(--fs-ui);
  color: var(--text-2);
  line-height: 1.7;
}
/* 首次使用指引（发起评测区顶部） */
.first-hint { margin-bottom: var(--space-3); }

/* ─── 厂商评测 · 场景选择（V00：A 实调 / B 文件臂）与指引（V02） ─── */
.scen-hub { display: grid; gap: var(--space-3); }
.scen-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap: var(--space-3); align-items: start; }
.scen-card { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius-md); padding: var(--space-4); display: flex; flex-direction: column; gap: var(--space-2); }
.scen-card.a { border-top: 3px solid var(--primary); }
.scen-card.b { border-top: 3px solid var(--violet); }
.scen-head { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; }
.scen-letter { display: inline-flex; align-items: center; justify-content: center; width: 26px; height: 26px; border-radius: var(--radius-ctl); font-weight: 700; }
.scen-card.a .scen-letter { background: var(--primary-soft); color: var(--primary); }
.scen-card.b .scen-letter { background: var(--violet-soft); color: var(--violet); }
.scen-title { font-weight: 700; }
.scen-desc { margin: 0; font-size: var(--fs-sm); color: var(--text-2); line-height: 1.7; }
.scen-steps { margin: 0; padding-left: 18px; font-size: var(--fs-sm); color: var(--text-2); line-height: 1.8; }
.scen-steps code { font-size: var(--fs-sm); }
.scen-flow { display: flex; align-items: center; gap: var(--space-1); flex-wrap: wrap; font-size: var(--fs-sm); }
.scen-flow .step { background: var(--violet-soft); color: var(--violet); border-radius: var(--radius-ctl); padding: 2px 8px; white-space: nowrap; }
.scen-flow .arr { color: var(--muted); }
.scen-note { margin: 0; }
.scen-status { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; padding: var(--space-2); background: var(--surface-2); border-radius: var(--radius-ctl); }
.scen-status .lbl { font-size: var(--fs-sm); color: var(--muted); }
.scen-actions { display: flex; gap: var(--space-2); margin-top: auto; padding-top: var(--space-2); }
/* V02 接入指引步骤 */
.guide-steps { margin-bottom: var(--space-3); }
/* V01 列表：状态单元格 / 表内提示行 / 表尾入口 */
.vendor-status-cell { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.cell-note { margin: 2px 0 0; }
.vendor-foot { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); flex-wrap: wrap; margin-top: var(--space-2); }
</style>