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
import { ref, computed, onMounted } from 'vue'
import { errMsg } from '../lib/err'
import { EVAL_DEFAULTS } from '../lib/eval'
import {
  BENCHMARKS,
  LAYER_ORDER,
  LAYER_NAMES,
  type LayerView,
  reportLabel,
  summaryVerdict,
  digestVerdictOf,
  reportDigestLines,
  diffRowsOf,
} from '../lib/evalDisplay'
import { useEvalReports } from '../composables/useEvalReports'
import { useOfflineArm } from '../composables/useOfflineArm'
import { useEvalJob } from '../composables/useEvalJob'
import { useEvalReportView } from '../composables/useEvalReportView'
import { useProviderArms } from '../composables/useProviderArms'
import { useProviderMatrix } from '../composables/useProviderMatrix'
import EvalRunTab from './eval/EvalRunTab.vue'
import EvalReportsTab from './eval/EvalReportsTab.vue'
import EvalVendorTab from './eval/EvalVendorTab.vue'
import { useVendorEval } from '../composables/useVendorEval'
import { useGecStore } from '../stores/gec'

import { LButton, toast } from '../ui'
import { api } from '../api/client'
import type { EvalRunRequest } from '../types'

/** 跨视图导航（V01/V02「看端点」→ 进化中心 · 端点管理 tab） */
const store = useGecStore()

// ─────────────────────────── 运行表单 ───────────────────────────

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
/** 测评服务（eval_server :4807）不可达 → 顶部 X01 横幅 */
const serviceDown = ref(false)
/** X04 已跑过提醒（导出命中）/ X05 回收被拒（gold 已发新版） */
const dupReminder = ref(false)
const rejectNotice = ref(false)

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

// ─────────────────────── 报告 / 任务轮询 → useEvalReportView + useEvalJob ───────────────────────

// 报告本体 / 副标题 / A/B 对比取数；历史列表在 useEvalReports（与进化中心共用同一拉取实现）
const { report, loadReport, reportDesc, compareA, compareB, reportA, reportB, loadCompare } =
  useEvalReportView()
const { reports, reportsLoading, loadReports } = useEvalReports()

// 任务轮询核心（job / 单臂轮询 / 卸载清理）；单臂善后 = 取报告 + 刷新历史列表
const { job, running, pollJob, pollRun, resetArmState, isAborted } = useEvalJob({
  afterArmDone: async (reportId) => {
    if (reportId) await loadReport(reportId)
    await loadReports()
  },
})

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
  resetArmState()
  report.value = null
  try {
    for (const arm of arms) {
      const body: EvalRunRequest = { ...base, arm, smoke_policy: smokePolicy.value }
      if (batchId) body.batch_id = batchId
      await pollRun(body, base.subset ?? 0)
      // 本批已发生实调 → 批内后续臂显示「已批准」不再拦
      if (withProvider) providerApproved.value = true
      if (isAborted()) break
    }
  } catch (e) {
    toast(`评测发起失败：${errMsg(e)}`, 'danger')
  } finally {
    running.value = false
  }
}

// ───── 第三批：外部端点（provider）臂 · 同批多臂 · 冒烟批次锁 → useProviderArms ─────
const {
  smokePolicy,
  providers,
  providerSel,
  providerApproved,
  loadProviders,
  toggleProviderArm,
  providerReuseHint,
} = useProviderArms({ form, reports })

// ───── 离线臂（文件臂）：导出 / 回收 / 台账 / 跑臂 → useOfflineArm composable ─────
// 跑臂前置（running / 中止轮询 / 清报告）与轮询本体经 launchArm 闭包接回组件核心
const {
  offlineView,
  runningOfflineVendor,
  offlineRunsMap,
  offlineBusy,
  offlineIngestBusy,
  offlineVendor,
  offlineConfirm,
  offlineForce,
  offlineLast,
  offlineFileEl,
  offlineIngestTarget,
  downloadingPackage,
  offlineRunList,
  loadOfflineRuns,
  exportOfflinePackage,
  pickOfflineArtifact,
  onOfflineArtifactPicked,
  openIngest,
  downloadPackage,
  runArmFromLedger,
  runIngestedArm,
  reexportAsNewBatch,
  forceReingest,
} = useOfflineArm({
  form,
  dupReminder,
  rejectNotice,
  launchArm: async (body, total) => {
    running.value = true
    resetArmState()
    report.value = null
    try {
      await pollRun(body, total)
    } finally {
      running.value = false
    }
  },
  onArmDone: () => {
    activeTab.value = 'eval' // O03 → E03：离线臂完成直接看报告
  },
})

// C03 provider 矩阵：同 gold digest 下每臂最新报告并排 → useProviderMatrix
const { matrixEntries, matrixLoading, matrixCols, runProviderMatrix } = useProviderMatrix({
  reports,
  benchmark: () => form.value.benchmark,
})

// ───── 厂商评测（V00 / V01 / V02 / V04 投影）→ useVendorEval composable ─────
const {
  vendorEvaluable,
  vendorTagTitle,
  vendorEvaluableCount,
  offlineStats,
  vendorRows,
  vendorCols,
  blockedVendorId,
  blockedRow,
  showBlocked,
  dismissBlocked,
  providerReportNote,
  offlineReportNote,
} = useVendorEval({ providers, offlineRunList, reports, report })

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
const latestReport = computed(() => reports.value[0] ?? null)
const latestVerdict = computed(() => (latestReport.value ? summaryVerdict(latestReport.value) : null))

// ─────────────────────── 层级展示 ───────────────────────


const layerRows = computed<LayerView[]>(() => {
  if (!report.value) return []
  return LAYER_ORDER.filter((k) => report.value!.layers[k]).map((k) => ({
    name: LAYER_NAMES[k] ?? k,
    ...report.value!.layers[k],
  }))
})


/** 结论标签：阈值逻辑在 lib/evalDisplay（历史列表 summaryVerdict 同一分档） */
const digestVerdict = computed(() => digestVerdictOf(report.value?.overall.r_strict))

/** 白话报告解读：三行生成逻辑在 lib/evalDisplay（有行级单测） */
const reportDigest = computed(() => reportDigestLines(report.value))

/** A/B 对比差异行：行构造在 lib/evalDisplay */
const diffRows = computed(() => diffRowsOf(reportA.value, reportB.value))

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

// ─────────────────────── 原语绑定辅助（纯展示层，不改作业逻辑） ───────────────────────

const asStr = (v: string | number): string => String(v)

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



// ── 三个 tab 子组件的上下文：父脚本绑定压平成对象传入（子组件解构回裸名）──
const evalCtx = {
  ablDecision,

  ablKnowledge,

  ablL3,

  activeTab,

  armSelectOptions,

  asStr,

  blockedRow,

  cancelVendorEntry,

  compareA,

  compareB,

  compareOptions,

  currentBm,

  diffRows,

  digestVerdict,

  dismissBlocked,

  downloadPackage,

  downloadingPackage,

  dupReminder,

  evalAdvanced,

  evalProviderArm,

  exportOfflinePackage,

  forceReingest,

  form,

  gotoReportsList,

  gotoVendorHub,

  job,

  latestReport,

  latestVerdict,

  layerRows,

  matrixCols,

  matrixEntries,

  matrixLoading,

  offlineBusy,

  offlineConfirm,

  offlineFileEl,

  offlineForce,

  offlineIngestBusy,

  offlineIngestTarget,

  offlineLast,

  offlineReportNote,

  offlineRunList,

  offlineStats,

  offlineVendor,

  offlineView,

  onOfflineArtifactPicked,

  openCompare,

  openCustomForm,

  openEndpointAdmin,

  openIngest,

  openLatestReport,

  openMatrix,

  providerApproved,

  providerReportNote,

  providerReuseHint,

  providerSel,

  providers,

  reexportAsNewBatch,

  rejectNotice,

  report,

  reportA,

  reportB,

  reportDesc,

  reportDigest,

  reports,

  reportsLoading,

  reportsView,

  resetToStart,

  runArmFromLedger,

  runIngestedArm,

  running,

  runningOfflineVendor,

  serviceDown,

  setSplit,

  setSubset,

  showBlocked,

  smokePolicy,

  splitOptions,

  startCompareFromReport,

  startDefaultRun,

  toggleProviderArm,

  vendorCols,

  vendorEntry,

  vendorEvaluable,

  vendorEvaluableCount,

  vendorRows,

  vendorTagTitle,
}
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

    <!-- 发起评测 tab → ./eval/EvalRunTab.vue（状态经 :ctx 注入） -->
    <EvalRunTab :ctx="evalCtx" />
    <!-- 历史报告 tab → ./eval/EvalReportsTab.vue -->
    <EvalReportsTab :ctx="evalCtx" />
    <!-- 厂商评测 tab → ./eval/EvalVendorTab.vue -->
    <EvalVendorTab :ctx="evalCtx" />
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

/* 最近报告速览 */

/* 测评表单：主操作行 + 高级选项折叠区（T2-2） */

.eval-advanced { margin-top: var(--space-2); }

/* 表单字段布局 */

/* 白话解读卡（报告人性化：结论标签 + 叙述行，全部由报告数据生成） */

/* 首次使用指引（发起评测区顶部） */

/* ─── 厂商评测 · 场景选择（V00：A 实调 / B 文件臂）与指引（V02） ─── */

/* V02 接入指引步骤 */

/* V01 列表：状态单元格 / 表内提示行 / 表尾入口 */

</style>
