<script setup lang="ts">
import { ref, computed, onMounted, watch } from 'vue'
import { errMsg } from '../lib/err'
import { fmtNum, pct } from '../lib/format'
import { EVAL_DEFAULTS } from '../lib/eval'
import { useEvalReports } from '../composables/useEvalReports'
import { useGecStore } from '../stores/gec'

import {
  LButton,
  LDot,
  LEmpty,
  LSection,
  LSegmented,
  LSelect,
  LInput,
  LSwitch,
  LTable,
  LTag,
  toast,
} from '../ui'
import type { LColumn } from '../ui'
import { api } from '../api/client'
import ObservabilityPanel from './ObservabilityPanel.vue'
import ProvidersPanel from './ProvidersPanel.vue'
import type {
  ReflectionCenterReport,
  ReflectionCenterSuggestion,
  ReflectionEvalLayer,
  ReflectionReportSummary,
  ReflectionStat,
  ReflectionSuggestionRow,
  ContributionLayer,
  DomainPool,
  LlmTrainingData,
  TrainingJobRow,
  TrainLexiconApplyResponse,
  ContributionResponse,
  OptimizationRound,
  RoundEvaluateResponse,
  RoundReport,
  RoundReportAction,
} from '../types'

type ActiveTab = 'reflect' | 'train' | 'contribution' | 'providers' | 'observability'
const activeTab = ref<ActiveTab>('reflect')
const TAB_OPTIONS: { value: ActiveTab; label: string }[] = [
  { value: 'reflect', label: '反思' },
  { value: 'train', label: '训练' },
  { value: 'contribution', label: '贡献与轮次' },
  { value: 'providers', label: '端点管理' },
  { value: 'observability', label: '可观测' },
]
const store = useGecStore()

// tab 级导航（T1-4）：反思「执行建议」成功后 → 自动切到「训练」tab 查看作业结果；
// 测评中心「厂商评测」跨视图跳「端点管理」也走同一通道。视图是 v-else-if 互斥挂载，
// 本组件挂载时导航请求可能已写入 store，故 watch 须 immediate；消费后清空 navTab，
// 防止陈旧值在下次全新挂载（用户从别的视图切回来）时误跳 tab。
watch(
  () => store.navTabNonce,
  (n) => {
    if (n > 0 && store.navTab) {
      activeTab.value = store.navTab
      store.navTab = null
    }
  },
  { immediate: true },
)

// ─────────────────────── 测评报告（贡献与轮次的数据来源） ───────────────────────

// 与「测评中心」历史报告共用同一拉取实现（含降级提示；本视图只取列表数据）
const { reports, loadReports } = useEvalReports()

// ─────────────────────────── 反思中心（P1） ───────────────────────────

const reflectLang = ref('zh')
const reflectIncludeEval = ref(true)
const reflectRunning = ref(false)
const reflectReport = ref<ReflectionCenterReport | null>(null)
const reflectReports = ref<ReflectionReportSummary[]>([])
const reflectSuggestions = ref<ReflectionSuggestionRow[]>([])
const sugStatusFilter = ref('')

const SUG_KIND_NAMES: Record<string, string> = {
  lexicon_condition: '词表条件化',
  rule_tune: '规则调参',
  l3_sample: 'L3 样本',
  llm_arm: 'LLM 臂',
  lexicon_add: '改错对补充',
}
const SUG_STATUS_NAMES: Record<string, string> = {
  pending: '待处理',
  applied: '已执行',
  consumed: '已消费',
  dismissed: '已忽略',
}

async function runReflect() {
  reflectRunning.value = true
  reflectReport.value = null
  try {
    const r = await api.runReflect({
      lang: reflectLang.value,
      include_eval: reflectIncludeEval.value,
    })
    reflectReport.value = r.report
    void loadReflectSuggestions()
    void loadReflectReports()
  } catch (e) {
    toast(`反思报告生成失败：${errMsg(e)}`, 'danger')
  } finally {
    reflectRunning.value = false
  }
}

async function loadReflectReports() {
  try {
    const r = await api.listReflectReports()
    reflectReports.value = r.reports
  } catch (e) {
    toast(`反思报告列表加载失败：${errMsg(e)}`, 'warn')
  }
}

async function loadReflectReport(id: number) {
  try {
    const r = await api.getReflectReport(id)
    reflectReport.value = r.report
    void loadReflectSuggestions()
  } catch (e) {
    toast(`报告加载失败：${errMsg(e)}`, 'danger')
  }
}

async function loadReflectSuggestions() {
  try {
    const r = await api.listReflectSuggestions(sugStatusFilter.value || undefined, undefined)
    reflectSuggestions.value = r.suggestions
  } catch (e) {
    toast(`建议队列加载失败：${errMsg(e)}`, 'warn')
  }
}

async function setSuggestionStatus(id: number, status: string) {
  try {
    await api.updateReflectSuggestion(id, status)
    toast(`建议 #${id} 已标记为「${SUG_STATUS_NAMES[status] ?? status}」`, 'ok')
    void loadReflectSuggestions()
  } catch (e) {
    toast(`状态更新失败：${errMsg(e)}`, 'danger')
  }
}

// 改错对补充（lexicon_add，知识源发布反哺）：采纳 → 写入学习知识（向量召回层）
async function adoptLexiconAdd(row: ReflectionSuggestionRow) {
  const p = row.payload as {
    lang?: string
    wrong?: string
    right?: string
    error_type?: string
  }
  if (!p?.wrong || !p?.right) {
    toast('建议载荷缺少 wrong / right，无法采纳', 'warn')
    return
  }
  runningSuggestion.value = row.id
  try {
    await api.addLearnedKnowledge({
      lang: p.lang ?? row.lang,
      text: p.wrong,
      error_type: p.error_type ?? '',
      correction: p.right,
      source: 'knowledge_ingest',
    })
    await api.updateReflectSuggestion(row.id, 'applied')
    toast(`已采纳：「${p.wrong} → ${p.right}」进入学习知识召回库`, 'ok')
    void loadReflectSuggestions()
  } catch (e) {
    toast(`采纳失败：${errMsg(e)}`, 'danger')
  } finally {
    runningSuggestion.value = null
  }
}

// ─────────────────────────── 训练中心（P2） ───────────────────────────

const trainLang = ref('zh')
const poolCleanSentences = ref('')
const poolResult = ref<DomainPool | null>(null)
const poolBusy = ref(false)
const llmDataResult = ref<LlmTrainingData | null>(null)
const llmBusy = ref(false)
const l3RetrainResult = ref<Record<string, unknown> | null>(null)
const l3RetrainBusy = ref(false)
const lexRuleId = ref('')
const lexWords = ref('')
const lexResult = ref<TrainLexiconApplyResponse | null>(null)
const lexBusy = ref(false)
const trainJobs = ref<TrainingJobRow[]>([])
const trainJobsLoading = ref(false)
const jobStatusFilter = ref('')
const runningSuggestion = ref<number | null>(null)

const JOB_KIND_NAMES: Record<string, string> = {
  domain_pool: '领域池',
  l3_retrain: 'L3 重训练',
  lexicon_condition: '词表条件化',
  llm_data: 'LLM 训练数据',
}
const JOB_STATUS_NAMES: Record<string, string> = {
  proposed: '已提案',
  confirmed: '已确认',
  running: '执行中',
  completed: '已完成',
  failed: '失败',
}

async function loadTrainJobs() {
  trainJobsLoading.value = true
  try {
    const r = await api.listTrainingJobs(undefined, jobStatusFilter.value || undefined)
    trainJobs.value = r.jobs
  } catch (e) {
    toast(`作业列表加载失败：${errMsg(e)}`, 'warn')
  } finally {
    trainJobsLoading.value = false
  }
}

async function buildPool() {
  poolBusy.value = true
  try {
    const clean = poolCleanSentences.value
      .split('\n')
      .map((s) => s.trim())
      .filter(Boolean)
    const r = await api.trainBuildPool({ lang: trainLang.value, clean_sentences: clean })
    poolResult.value = r.pool
    toast(`领域池已构建：${r.pool.total} 条（error ${r.pool.error_count} / clean ${r.pool.clean_count}）`, 'ok')
    void loadTrainJobs()
  } catch (e) {
    toast(`领域池构建失败：${errMsg(e)}`, 'danger')
  } finally {
    poolBusy.value = false
  }
}

async function buildLlmData() {
  llmBusy.value = true
  try {
    const r = await api.trainBuildLlmData({ lang: trainLang.value })
    llmDataResult.value = r.data
    toast(`LLM 训练数据：${r.data.samples.length} 条 SFT 样本`, 'ok')
    void loadTrainJobs()
  } catch (e) {
    toast(`LLM 训练数据构建失败：${errMsg(e)}`, 'danger')
  } finally {
    llmBusy.value = false
  }
}

async function runL3Retrain() {
  l3RetrainBusy.value = true
  try {
    const r = await api.trainRunL3Retrain({ lang: trainLang.value })
    l3RetrainResult.value = r.result
    const swapped = r.result['swapped'] === true
    toast(swapped ? 'L3 重训练完成：模型已热切换' : 'L3 重训练完成（保留旧模型）', 'ok')
    void loadTrainJobs()
  } catch (e) {
    toast(`L3 重训练失败（feature-model 服务可达？）：${errMsg(e)}`, 'danger')
    void loadTrainJobs()
  } finally {
    l3RetrainBusy.value = false
  }
}

async function applyLexicon() {
  lexBusy.value = true
  try {
    const words = lexWords.value
      .split('\n')
      .map((s) => s.trim())
      .filter(Boolean)
    const r = await api.trainApplyLexicon({
      lang: trainLang.value,
      rule_id: lexRuleId.value || undefined,
      words: words.length ? words : undefined,
    })
    lexResult.value = r
    toast(`条件化入库：${r.applied.length} 条新增（${r.skipped} 条已存在）`, 'ok')
    void loadTrainJobs()
  } catch (e) {
    toast(`条件化入库失败：${errMsg(e)}`, 'danger')
  } finally {
    lexBusy.value = false
  }
}

/** 训练作业结果摘要（T1-4）：与「训练」tab 作业表「结果」列同一语义，
 *  用于「执行建议」成功后的即时反馈（用户不必等切 tab 才知道结果） */
function jobResultSummary(result: Record<string, unknown>): string {
  if (result.error != null) return String(result.error)
  if (result.n_samples != null) return `${result.n_samples} 条样本`
  if (Array.isArray(result.applied))
    return `${result.applied.length} 条入库（${result.skipped ?? 0} 已存在）`
  if (result.swapped != null)
    return `热切换=${result.swapped}（F1 ${result.before_f1 ?? '—'} → ${result.after_f1 ?? '—'}）`
  if (result.total != null)
    return `池 ${result.total} 条（error ${result.error_count} / clean ${result.clean_count}）`
  return ''
}

/** 建议 → 训练作业（P1 → P2 消费入口；rule_tune 为人工操作，不可执行）
 *  执行成功后自动切到「训练」tab：作业行的完整结果在那里可查 */
async function runSuggestion(id: number) {
  runningSuggestion.value = id
  try {
    const r = await api.trainRunSuggestion(id)
    const summary = jobResultSummary(r.result)
    toast(
      `建议 #${id} 已执行：${JOB_KIND_NAMES[r.job_kind] ?? r.job_kind} 作业 #${r.job_id}` +
        (summary ? `（${summary}）` : ''),
      'ok',
    )
    store.requestNavTab('train')
    void loadReflectSuggestions()
    void loadTrainJobs()
  } catch (e) {
    toast(`建议执行失败（作业已记录为 failed，可重试）：${errMsg(e)}`, 'danger')
    void loadReflectSuggestions()
    void loadTrainJobs()
  } finally {
    runningSuggestion.value = null
  }
}

onMounted(() => {
  void loadReflectReports()
  void loadReflectSuggestions()
  void loadTrainJobs()
  void loadReports()
})

// ─────────────────────────── 贡献与轮次（P3） ───────────────────────────

/** 已有报告组（按 benchmark/split/arm/mode 去重，新→旧）——候选直接来自测评报告列表 */
const contribGroups = computed(() => {
  const m = new Map<
    string,
    { key: string; benchmark: string; split: string | null; arm: string; mode: string; count: number; ts: string }
  >()
  for (const r of reports.value) {
    const key = [r.benchmark, r.split ?? '', r.arm, r.mode].join('|')
    const g = m.get(key)
    if (g) {
      g.count += 1
      if (r.ts > g.ts) g.ts = r.ts
    } else {
      m.set(key, { key, benchmark: r.benchmark, split: r.split ?? null, arm: r.arm, mode: r.mode, count: 1, ts: r.ts })
    }
  }
  return [...m.values()].sort((a, b) => b.ts.localeCompare(a.ts))
})

/** 选中的报告组（空 = 自动取最新组） */
const contribGroup = ref('')
const contribLoading = ref(false)
const contribution = ref<ContributionResponse | null>(null)

function groupLabel(g: { benchmark: string; split: string | null; arm: string; mode: string; count: number }) {
  return `${g.benchmark} / ${g.split ?? '—'} / ${g.arm} / ${g.mode}（${g.count} 份报告）`
}

/** 一键测量层级贡献：自动补跑缺失报告（全开 → 决策层关 → L3 层关 → 知识层关，逐层单次），跑完自动出表 */
type AblStep = {
  key: 'full' | 'decision' | 'l3' | 'knowledge'
  label: string
  spec: { decision?: boolean; l3?: boolean; knowledge?: boolean } | null
  status: 'pending' | 'running' | 'done' | 'skipped' | 'error'
  prog?: { done: number; total: number }
  note?: string
}
const ablPlan = ref<AblStep[]>([])
const ablRunning = ref(false)

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

/** 报告消融字段是否与目标规格一致（full = 无消融；单层关 ≠ 双关） */
function ablationMatches(
  abl: { decision?: boolean; l3?: boolean; knowledge?: boolean } | null | undefined,
  spec: AblStep['spec'],
) {
  if (spec === null) return !abl
  const a = abl ?? {}
  if (spec.decision === false) return a.decision === false && a.l3 !== false && a.knowledge !== false
  if (spec.l3 === false) return a.l3 === false && a.decision !== false && a.knowledge !== false
  if (spec.knowledge === false) return a.knowledge === false && a.decision !== false && a.l3 !== false
  return false
}

async function autoMeasure() {
  if (ablRunning.value) return
  if (reports.value.length === 0) await loadReports()
  // 选定组；无任何报告时退回「测评中心」默认参数（一键 = 连基线评测也代跑）
  const g =
    contribGroups.value.find((x) => x.key === contribGroup.value) ?? {
      key: '',
      benchmark: EVAL_DEFAULTS.benchmark,
      split: EVAL_DEFAULTS.split,
      arm: EVAL_DEFAULTS.arm,
      mode: EVAL_DEFAULTS.mode,
      count: 0,
      ts: '',
    }
  const inGroup = reports.value.filter(
    (r) =>
      r.benchmark === g.benchmark &&
      (r.split ?? null) === g.split &&
      r.arm === g.arm &&
      r.mode === g.mode,
  )
  const specs: { key: AblStep['key']; label: string; spec: AblStep['spec'] }[] = [
    { key: 'full', label: '全开（各层全开）', spec: null },
    { key: 'decision', label: '关闭决策层', spec: { decision: false } },
    { key: 'l3', label: '关闭 L3 层', spec: { l3: false } },
    { key: 'knowledge', label: '关闭知识层', spec: { knowledge: false } },
  ]
  ablPlan.value = specs.map((s) => ({
    ...s,
    status: inGroup.some((r) => ablationMatches(r.ablation, s.spec)) ? 'skipped' : 'pending',
    note: undefined,
  }))
  ablRunning.value = true
  let failed = false
  for (const step of ablPlan.value) {
    if (step.status === 'skipped' || failed) continue
    step.status = 'running'
    try {
      const r = await api.runEval({
        benchmark: g.benchmark,
        split: g.split,
        arm: g.arm,
        mode: g.mode as 'capability' | 'funnel',
        ablation: step.spec,
        subset: EVAL_DEFAULTS.subset,
        seed: EVAL_DEFAULTS.seed,
        workers: EVAL_DEFAULTS.workers,
        fresh: false,
      })
      for (;;) {
        const j = await api.evalJob(r.job_id)
        step.prog = j.progress
        if (j.status === 'done') break
        if (j.status === 'error') throw new Error(j.error || '评测失败')
        await sleep(3000)
      }
      step.status = 'done'
    } catch (e) {
      step.status = 'error'
      step.note = errMsg(e)
      failed = true
      break
    }
  }
  ablRunning.value = false
  if (!failed) {
    await loadReports()
    await loadContributions()
  }
}

async function loadContributions() {
  contribLoading.value = true
  try {
    if (reports.value.length === 0) await loadReports()
    const g = contribGroups.value.find((x) => x.key === contribGroup.value)
    contribution.value = await api.evalContributions({
      benchmark: g?.benchmark ?? null,
      split: g?.split ?? null,
      arm: g?.arm ?? null,
      mode: g?.mode ?? null,
    })
  } catch (e) {
    toast(`贡献测量失败：${errMsg(e)}`, 'danger')
  } finally {
    contribLoading.value = false
  }
}

const roundLang = ref('zh')
const roundEvalResult = ref<RoundEvaluateResponse | null>(null)
const roundEvaluating = ref(false)
const rounds = ref<OptimizationRound[]>([])
const roundsLoading = ref(false)
const actingRoundId = ref<number | null>(null)

async function evaluateRound() {
  roundEvaluating.value = true
  try {
    roundEvalResult.value = await api.roundEvaluate({ lang: roundLang.value })
    if (roundEvalResult.value.action === 'round_proposed') {
      toast(`轮次 #${roundEvalResult.value.round!.id} 已提案（待人工确认）`, 'ok')
    } else {
      toast('无需开轮：' + (roundEvalResult.value.reasons ?? []).join('；'), 'info')
    }
    await loadRounds()
  } catch (e) {
    toast(`自动评估失败：${errMsg(e)}`, 'danger')
  } finally {
    roundEvaluating.value = false
  }
}

async function loadRounds() {
  roundsLoading.value = true
  try {
    const r = await api.roundList(roundLang.value || undefined)
    rounds.value = r.rounds
  } catch (e) {
    toast(`轮次列表加载失败：${errMsg(e)}`, 'danger')
  } finally {
    roundsLoading.value = false
  }
}

async function confirmRound(id: number) {
  actingRoundId.value = id
  try {
    await api.roundConfirm(id)
    toast(`轮次 #${id} 已确认`, 'ok')
    await loadRounds()
  } catch (e) {
    toast(`确认失败：${errMsg(e)}`, 'danger')
  } finally {
    actingRoundId.value = null
  }
}

async function rejectRound(id: number) {
  actingRoundId.value = id
  try {
    await api.roundReject(id)
    toast(`轮次 #${id} 已拒绝`, 'ok')
    await loadRounds()
  } catch (e) {
    toast(`拒绝失败：${errMsg(e)}`, 'danger')
  } finally {
    actingRoundId.value = null
  }
}

async function executeRound(id: number) {
  actingRoundId.value = id
  try {
    const r = await api.roundExecute(id)
    toast(
      `轮次 #${id} ${r.round.status === 'completed' ? '执行完成' : '执行失败'}`,
      r.round.status === 'completed' ? 'ok' : 'danger',
    )
    await loadRounds()
  } catch (e) {
    toast(`执行失败：${errMsg(e)}`, 'danger')
  } finally {
    actingRoundId.value = null
  }
}

// 轮次报告（聚合视图：背景 + 各动作完整结果 + 执行后测评证据）
const roundReport = ref<RoundReport | null>(null)
const roundReportVisible = ref(false)
const roundReportLoading = ref(false)

async function viewRoundReport(id: number) {
  roundReportVisible.value = true
  roundReportLoading.value = true
  try {
    roundReport.value = await api.roundReport(id)
  } catch (e) {
    toast(`报告加载失败：${errMsg(e)}`, 'danger')
    roundReportVisible.value = false
  } finally {
    roundReportLoading.value = false
  }
}

function roundActionsLabel(row: OptimizationRound): string {
  return (row.actions ?? []).map((a) => `${a.kind}→${a.target}`).join('、')
}

type LTone = 'neutral' | 'ok' | 'warn' | 'danger' | 'accent'

function roundStatusTone(status: string): LTone {
  switch (status) {
    case 'proposed':
      return 'warn'
    case 'confirmed':
    case 'running':
      return 'accent'
    case 'completed':
      return 'ok'
    case 'failed':
      return 'danger'
    default:
      return 'neutral'
  }
}

function roundResultSummary(row: OptimizationRound): string {
  const acts = (row.result?.actions ?? []) as { kind: string; status: string; error?: string }[]
  if (!acts.length) return ''
  return acts
    .map((a) => `${a.kind}→${a.status}${a.error ? `（${a.error}）` : ''}`)
    .join('；')
}

// ─────────────────────────── 闭环导览（T2-1） ───────────────────────────
// 新用户面对 4 个 tab 不知道从哪开始。导览条按真实状态动态高亮「建议的下一步」：
// 无测评报告 → 先跑基线；有 pending 建议 → 去反思消费；有未处理作业 → 去训练查看；
// 否则高亮当前 tab。点步骤可跳转（「检测积累」跳回检测工作区、「测评」跳测评中心）。
const evoSteps: {
  key: string
  label: string
  tab?: 'reflect' | 'train' | 'contribution' | null
  view?: 'eval'
}[] = [
  { key: 'detect', label: '检测积累', tab: null },
  { key: 'reflect', label: '反思', tab: 'reflect' },
  { key: 'train', label: '训练', tab: 'train' },
  { key: 'eval', label: '测评', view: 'eval' },
]
const evoPendingSuggestions = computed(() =>
  reflectSuggestions.value.filter((s) => s.status === 'pending').length,
)
const evoActionableJobs = computed(() =>
  trainJobs.value.filter((j) => j.status === 'proposed' || j.status === 'failed').length,
)
const evoRecommended = computed<{ idx: number; hint: string }>(() => {
  if (reports.value.length === 0)
    return {
      idx: 3,
      hint: '尚无测评报告：先在「测评中心」跑一次当前状态基线（默认参数即可），后续改进才有量化依据',
    }
  if (evoPendingSuggestions.value > 0)
    return {
      idx: 1,
      hint: `${evoPendingSuggestions.value} 条待处理建议：到「反思」查看并消费（执行 / 忽略）`,
    }
  if (evoActionableJobs.value > 0)
    return {
      idx: 2,
      hint: `${evoActionableJobs.value} 个训练作业待处理（proposed / failed）：到「训练」查看`,
    }
  const cur = evoSteps.findIndex((s) => s.tab === activeTab.value)
  return { idx: cur >= 0 ? cur : 0, hint: '' }
})
function goEvoStep(idx: number) {
  const s = evoSteps[idx]
  if (!s) return
  if (s.view) store.requestNav(s.view)
  else if (s.tab) activeTab.value = s.tab
  else store.requestNav('workspace')
}

// ─────────────────────── 原语绑定辅助（纯展示层，不改作业逻辑） ───────────────────────

const asStr = (v: string | number): string => String(v)

const LANG_OPTIONS = [
  { value: 'zh', label: 'zh' },
  { value: 'en', label: 'en' },
]
const sugStatusOptions = computed(() => [
  { value: '', label: '全部' },
  ...Object.entries(SUG_STATUS_NAMES).map(([value, label]) => ({ value, label })),
])
const jobStatusOptions = computed(() => [
  { value: '', label: '全部' },
  ...Object.entries(JOB_STATUS_NAMES).map(([value, label]) => ({ value, label })),
])
const contribGroupOptions = computed(() => [
  { value: '', label: '自动（取最新组）' },
  ...contribGroups.value.map((g) => ({ value: g.key, label: groupLabel(g) })),
])

function setPoolText(e: Event) {
  poolCleanSentences.value = (e.target as HTMLTextAreaElement).value
}
function setLexWords(e: Event) {
  lexWords.value = (e.target as HTMLTextAreaElement).value
}
function onSugFilter(v: string | number) {
  sugStatusFilter.value = String(v)
  void loadReflectSuggestions()
}
function onJobFilter(v: string | number) {
  jobStatusFilter.value = String(v)
  void loadTrainJobs()
}

function trainStatusTone(status: string): LTone {
  return status === 'failed' ? 'danger' : status === 'completed' ? 'ok' : 'warn'
}
function sugStatusTone(status: string): LTone {
  return status === 'pending' ? 'warn' : status === 'dismissed' ? 'neutral' : 'ok'
}
function ablStepTone(s: AblStep['status']): LTone {
  return s === 'done' || s === 'skipped' ? 'ok' : s === 'error' ? 'danger' : s === 'running' ? 'warn' : 'neutral'
}
function ablStepLabel(s: AblStep['status']): string {
  return s === 'skipped' ? '已有，跳过' : s === 'running' ? '运行中' : s === 'done' ? '完成' : s === 'error' ? '失败' : '等待'
}
function ablDotTone(s: AblStep['status']): 'ok' | 'warn' | 'danger' | 'muted' {
  return s === 'done' || s === 'skipped' ? 'ok' : s === 'error' ? 'danger' : s === 'running' ? 'warn' : 'muted'
}

/** 训练作业结果摘要（与 jobResultSummary 同语义；行内空值回退破折号） */
function resHint(row: TrainingJobRow): string {
  return row.result ? jobResultSummary(row.result) || '—' : '—'
}

// ─────────────────────── LTable 列定义 ───────────────────────

const statCols: LColumn<ReflectionStat>[] = [
  { key: 'source', label: '层', width: '110px' },
  { key: 'rule_id', label: '规则', width: '140px' },
  { key: 'adopted', label: '采纳', width: '80px', align: 'right' },
  { key: 'rejected', label: '放弃', width: '80px', align: 'right' },
  { key: 'last_at', label: '最近', width: '30%' },
]

const evalLayerCols: LColumn<ReflectionEvalLayer>[] = [
  { key: 'name', label: '层', width: '110px' },
  { key: 'f_beta', label: 'Fβ', width: '80px', align: 'right' },
  { key: 'recall_share', label: '召回份额', width: '100px', align: 'right' },
  { key: 'fp_overlap', label: 'FP 重叠', width: '90px', align: 'right' },
  { key: 'gate_f1', label: '门控 F1', width: '90px', align: 'right' },
]

const sugCols: LColumn<ReflectionCenterSuggestion>[] = [
  { key: 'kind', label: '类型', width: '120px' },
  { key: 'target', label: '目标', width: '140px' },
  { key: 'summary', label: '建议', width: '40%' },
  { key: 'evidence', label: '证据', width: '32%' },
]

const sugQueueCols: LColumn<ReflectionSuggestionRow>[] = [
  { key: 'kind', label: '类型', width: '120px' },
  { key: 'target', label: '目标', width: '140px' },
  { key: 'summary', label: '建议', width: '36%' },
  { key: 'status', label: '状态', width: '90px' },
  { key: 'ops', label: '操作', width: '260px' },
]

const reflectReportCols: LColumn<ReflectionReportSummary>[] = [
  { key: 'report', label: '报告', width: '50%' },
  { key: 'lang', label: '语言', width: '80px' },
  { key: 'n_suggestions', label: '建议数', width: '80px', align: 'right' },
]

const trainJobCols: LColumn<TrainingJobRow>[] = [
  { key: 'kind', label: '作业', width: '130px' },
  { key: 'lang', label: '语言', width: '70px' },
  { key: 'status', label: '状态', width: '90px' },
  { key: 'source', label: '来源建议', width: '90px' },
  { key: 'result', label: '结果', width: '36%' },
  { key: 'created_at', label: '时间', width: '170px' },
]

const contribCols: LColumn<ContributionLayer>[] = [
  { key: 'layer', label: '层', width: '110px' },
  { key: 'f_beta_full', label: 'Fβ 全开', width: '100px', align: 'right' },
  { key: 'f_beta_ablated', label: 'Fβ 该层关闭', width: '110px', align: 'right' },
  { key: 'delta', label: '边际贡献 Δ', width: '120px', align: 'right' },
  { key: 'tp_self', label: '自决 TP', width: '110px', align: 'right' },
]

const roundCols: LColumn<OptimizationRound>[] = [
  { key: 'id', label: '#', width: '50px', align: 'right' },
  { key: 'lang', label: '语言', width: '60px' },
  { key: 'status', label: '状态', width: '110px' },
  { key: 'reason', label: '原因 / 动作', width: '34%' },
  { key: 'ops', label: '操作', width: '220px' },
]

const roundActionCols: LColumn<RoundReportAction>[] = [
  { key: 'kind', label: '动作', width: '150px' },
  { key: 'target', label: '目标', width: '140px' },
  { key: 'summary', label: '结果摘要', width: '50%' },
]
</script>

<template>
  <div class="evolution-center">
    <!-- 闭环导览（T2-1）：按真实状态高亮建议的下一步；点步骤可跳转 -->
    <div class="evo-guide">
      <div class="evo-steps">
        <template v-for="(s, i) in evoSteps" :key="s.key">
          <span v-if="i > 0" class="evo-step-arrow">→</span>
          <button
            type="button"
            class="evo-step l-focusable"
            :class="{ 'is-done': i < evoRecommended.idx, 'is-current': i === evoRecommended.idx }"
            @click="goEvoStep(i)"
          >
            {{ s.label }}
          </button>
        </template>
      </div>
      <span v-if="evoRecommended.hint" class="evo-guide-hint">
        {{ evoRecommended.hint }}
      </span>
    </div>
    <LSegmented v-model="activeTab" :options="TAB_OPTIONS" class="evo-tabs" />
    <div class="evo-body">

      <div v-if="activeTab === 'reflect'">
        <LSection title="反思报告" desc="反馈聚合（采纳 / 放弃）+ 测评证据 → 发现 + 建议队列">
          <div class="compare-row">
            <LSelect
              class="field-select-narrow"
              :options="LANG_OPTIONS"
              :model-value="reflectLang"
              @update:model-value="reflectLang = asStr($event)"
            />
            <span class="field-inline">
              <LSwitch
                v-model="reflectIncludeEval"
                aria-label="含测评证据"
              />
              <span class="hint">含测评证据</span>
            </span>
            <LButton variant="primary" :loading="reflectRunning" @click="runReflect">
              生成反思报告
            </LButton>
          </div>
          <template v-if="reflectReport">
            <h4 class="sec-t">发现</h4>
            <ul class="findings">
              <li v-for="(f, i) in reflectReport.findings ?? []" :key="i">{{ f }}</li>
            </ul>
            <h4 class="sec-t">反馈统计</h4>
            <LTable :columns="statCols" :rows="reflectReport.stats ?? []" compact />
            <template
              v-if="reflectReport.eval_evidence && reflectReport.eval_evidence.report_id"
            >
              <h4 class="sec-t">
                测评证据（{{ reflectReport.eval_evidence.benchmark }} /
                {{ reflectReport.eval_evidence.arm }} · Fβ
                {{ (reflectReport.eval_evidence.f_beta ?? 0).toFixed(3) }}）
              </h4>
              <LTable :columns="evalLayerCols" :rows="reflectReport.eval_evidence.layers ?? []" compact>
                <template #col-f_beta="{ row }">{{ fmtNum(row.f_beta) }}</template>
                <template #col-recall_share="{ row }">{{ pct(row.recall_share) }}</template>
                <template #col-gate_f1="{ row }">{{ fmtNum(row.gate_f1) }}</template>
              </LTable>
            </template>
            <h4 class="sec-t">建议（{{ reflectReport.suggestions?.length ?? 0 }}）</h4>
            <LTable :columns="sugCols" :rows="reflectReport.suggestions ?? []" compact>
              <template #col-kind="{ row }">{{ SUG_KIND_NAMES[row.kind] ?? row.kind }}</template>
              <template #col-evidence="{ row }">
                <div v-for="(e, i) in row.evidence ?? []" :key="i" class="hint">{{ e }}</div>
              </template>
            </LTable>
          </template>
          <LEmpty
            v-else
            text="还没有反思报告"
            hint="点击「生成反思报告」聚合使用反馈（采纳 / 放弃）与测评证据"
          />
        </LSection>
        <LSection title="建议队列">
          <template #actions>
            <LSelect
              class="field-select-narrow"
              :options="sugStatusOptions"
              :model-value="sugStatusFilter"
              @update:model-value="onSugFilter"
            />
            <span class="hint">P2 训练中心消费入口：消费后标记已消费 / 忽略</span>
          </template>
          <LTable v-if="reflectSuggestions.length" :columns="sugQueueCols" :rows="reflectSuggestions" compact>
            <template #col-kind="{ row }">{{ SUG_KIND_NAMES[row.kind] ?? row.kind }}</template>
            <template #col-status="{ row }">
              <LTag :tone="sugStatusTone(row.status)">{{ SUG_STATUS_NAMES[row.status] ?? row.status }}</LTag>
            </template>
            <template #col-ops="{ row }">
              <span class="ops-row">
                <LButton
                  v-if="row.status === 'pending' && row.kind === 'lexicon_add'"
                  size="sm"
                  variant="primary"
                  :loading="runningSuggestion === row.id"
                  @click="adoptLexiconAdd(row)"
                >
                  采纳入召回库
                </LButton>
                <LButton
                  v-if="row.status === 'pending' && row.kind !== 'rule_tune' && row.kind !== 'lexicon_add'"
                  size="sm"
                  variant="primary"
                  :loading="runningSuggestion === row.id"
                  @click="runSuggestion(row.id)"
                >
                  执行
                </LButton>
                <LButton
                  v-if="row.status === 'pending'"
                  size="sm"
                  @click="setSuggestionStatus(row.id, 'consumed')"
                >
                  标记已消费
                </LButton>
                <LButton
                  v-if="row.status === 'pending'"
                  size="sm"
                  @click="setSuggestionStatus(row.id, 'dismissed')"
                >
                  忽略
                </LButton>
              </span>
            </template>
          </LTable>
          <LEmpty
            v-else
            text="暂无建议"
            hint="先在上方点「生成反思报告」——聚合使用反馈（采纳 / 放弃）与测评证据后自动生成"
          />
        </LSection>

        <LSection title="反思报告历史">
          <LTable :columns="reflectReportCols" :rows="reflectReports" compact>
            <template #col-report="{ row }">
              <LButton variant="ghost" size="sm" @click="loadReflectReport(row.id)">
                #{{ row.id }} · {{ row.created_at }}
              </LButton>
            </template>
          </LTable>
        </LSection>
      </div>

      <!-- ═══════════════ 训练（P2） ═══════════════ -->
      <div v-if="activeTab === 'train'">
        <LSection title="训练作业" desc="每次训练动作一行作业（状态机 proposed → confirmed → running → completed / failed）">
          <template #actions>
            <LSelect
              class="field-select-narrow"
              :options="jobStatusOptions"
              :model-value="jobStatusFilter"
              @update:model-value="onJobFilter"
            />
            <LButton size="sm" :loading="trainJobsLoading" @click="loadTrainJobs">刷新</LButton>
          </template>
          <p v-if="trainJobsLoading" class="hint">加载中…</p>
          <LTable :columns="trainJobCols" :rows="trainJobs" compact>
            <template #col-kind="{ row }">{{ JOB_KIND_NAMES[row.kind] ?? row.kind }}</template>
            <template #col-status="{ row }">
              <LTag :tone="trainStatusTone(row.status)">{{ JOB_STATUS_NAMES[row.status] ?? row.status }}</LTag>
            </template>
            <template #col-source="{ row }">
              {{ row.source_suggestion ? `#${row.source_suggestion}` : '—' }}
            </template>
            <template #col-result="{ row }">
              <span v-if="row.result?.error != null" class="job-err">{{ String(row.result.error) }}</span>
              <span v-else class="hint">{{ resHint(row) }}</span>
            </template>
          </LTable>
        </LSection>
        <div class="eval-grid">
          <LSection title="领域池构建">
            <template #actions>
              <LSelect
                class="field-select-narrow"
                :options="LANG_OPTIONS"
                :model-value="trainLang"
                @update:model-value="trainLang = asStr($event)"
              />
            </template>
            <div class="hint sec-gap">
              模型层反馈（adopt=error / reject=clean）+ 飞轮确认样本 + 增强器干净句（互补单侧分配去重）
            </div>
            <textarea
              class="l-area"
              rows="3"
              placeholder="增强器：干净句（每行一条；用户自有语料——基准集句子禁止入池，防污染）"
              :value="poolCleanSentences"
              @input="setPoolText"
            ></textarea>
            <div class="btn-row">
              <LButton variant="primary" size="sm" :loading="poolBusy" @click="buildPool">
                构建领域池
              </LButton>
            </div>
            <template v-if="poolResult">
              <h4 class="sec-t">
                池：{{ poolResult.total }} 条（error {{ poolResult.error_count }} / clean
                {{ poolResult.clean_count }}）
              </h4>
              <div class="hint">
                <div v-for="[src, n] in poolResult.by_source" :key="src">{{ src }} × {{ n }}</div>
              </div>
            </template>
          </LSection>

          <div class="stack-col">
            <LSection title="L3 重训练（飞轮）">
              <template #actions>
                <LButton variant="primary" size="sm" :loading="l3RetrainBusy" @click="runL3Retrain">
                  触发重训练
                </LButton>
              </template>
              <div class="hint">
                合并确认样本 → 重训练 → dev 评测 → 热切换（F1 显著退化时保留旧模型）
              </div>
              <div v-if="l3RetrainResult" class="hint sec-gap-top">
                热切换：{{ l3RetrainResult.swapped ? '是' : '否' }}
                <template v-if="l3RetrainResult.reason">（{{ l3RetrainResult.reason }}）</template>
                · F1：{{ l3RetrainResult.before_f1 ?? '—' }} →
                {{ l3RetrainResult.after_f1 ?? '—' }}
              </div>
            </LSection>

            <LSection title="词表条件化入库" desc="条件化排除条目（入库前先过测评消融）">
              <LInput
                v-model="lexRuleId"
                placeholder="规则 id（如 ZH_CONFUSABLE）"
                aria-label="规则 id"
              />
              <textarea
                class="l-area sec-gap-top"
                rows="2"
                placeholder="排除文本（每行一条）"
                :value="lexWords"
                @input="setLexWords"
              ></textarea>
              <div class="btn-row sec-gap-top">
                <LButton size="sm" :loading="lexBusy" @click="applyLexicon">入库</LButton>
                <span v-if="lexResult" class="hint">
                  {{ lexResult.applied.length }} 条新增（{{ lexResult.skipped }} 已存在）
                </span>
              </div>
            </LSection>

            <LSection title="LLM 训练数据">
              <template #actions>
                <LButton size="sm" :loading="llmBusy" @click="buildLlmData">
                  构建（SFT JSONL）
                </LButton>
              </template>
              <div class="hint">LLM 层 adopt 反馈（带修正）→ SFT 样本；可导出外部训练</div>
              <template v-if="llmDataResult">
                <div class="hint sec-gap-top">
                  {{ llmDataResult.samples.length }} 条样本（arm:
                  {{ llmDataResult.arm || '—' }}）
                </div>
                <pre v-if="llmDataResult.jsonl" class="hint jsonl-pre">{{ llmDataResult.jsonl }}</pre>
              </template>
            </LSection>
          </div>
        </div>
      </div>

      <!-- ═══════════════ 贡献与轮次（P3） ═══════════════ -->
      <div v-if="activeTab === 'contribution'">
        <LSection title="层级贡献测量（消融 Δ 常态化）">
          <div class="eval-grid">
            <div>
              <p class="hint">
                从测评报告派生：每层边际贡献 = Fβ(全开) − Fβ(该层关闭)。
                点「一键测量层级贡献」会自动补跑缺失的报告（一次只关一层），跑完直接出表。
              </p>
              <div class="field">
                <div class="field-label">报告组</div>
                <LSelect
                  class="field-select field-select-wide"
                  :options="contribGroupOptions"
                  :model-value="contribGroup"
                  :disabled="ablRunning"
                  @update:model-value="contribGroup = asStr($event)"
                />
              </div>
              <div class="btn-row">
                <LButton variant="primary" :loading="ablRunning" @click="autoMeasure">
                  一键测量层级贡献
                </LButton>
                <LButton :disabled="ablRunning" :loading="contribLoading" @click="loadContributions">
                  重新测量
                </LButton>
              </div>
              <ul v-if="ablPlan.length" class="l-timeline sec-gap-top">
                <li v-for="s in ablPlan" :key="s.key">
                  <LDot :tone="ablDotTone(s.status)" />
                  <LTag :tone="ablStepTone(s.status)">{{ ablStepLabel(s.status) }}</LTag>
                  <span>{{ s.label }}</span>
                  <span v-if="s.status === 'running' && s.prog" class="hint">{{ s.prog.done }}/{{ s.prog.total }} 句</span>
                  <span v-if="s.status === 'error'" class="job-err">{{ s.note }}</span>
                </li>
              </ul>
              <p v-if="ablRunning" class="hint sec-gap-top">
                后台顺序执行中；离开本页任务不中断，回来点「一键测量层级贡献」续跑
              </p>
            </div>
            <div v-if="contribution">
              <p class="hint">
                组：{{ contribution.group.benchmark }}
                <template v-if="contribution.group.split"> / {{ contribution.group.split }}</template>
                · 臂 {{ contribution.group.arm }} · {{ contribution.group.mode }}
                · 全开 Fβ <b>{{ contribution.table.f_beta_full?.toFixed(3) ?? '—' }}</b>
                <template v-if="contribution.table.f_beta_core != null">
                  · 核心基线（两层皆关）{{ contribution.table.f_beta_core.toFixed(3) }}</template>
                <LTag
                  v-if="contribution.table.f_beta_full != null && contribution.table.f_beta_full <= 0.05"
                  tone="warn"
                >
                  全开 Fβ 极低（{{ contribution.table.f_beta_full.toFixed(3) }}）：漏斗级联可能在上游丢失了大部分金句，看「测评」页该报告的 gate 召回 / LLM 触达率
                </LTag>
              </p>
              <LTable v-if="contribution.table.layers.length" :columns="contribCols" :rows="contribution.table.layers" compact>
                <template #col-f_beta_full="{ row }">{{ fmtNum(row.f_beta_full) }}</template>
                <template #col-f_beta_ablated="{ row }">{{ fmtNum(row.f_beta_ablated) }}</template>
                <template #col-delta="{ row }">
                  <b :class="row.delta >= 0 ? 'delta-up' : 'delta-down'">
                    {{ row.delta >= 0 ? '+' : '' }}{{ row.delta.toFixed(3) }}
                  </b>
                </template>
                <template #col-tp_self="{ row }">
                  <span>{{ row.tp_self ?? 0 }}</span>
                  <LTag v-if="row.topological" tone="neutral">拓扑</LTag>
                </template>
              </LTable>
              <p
                v-if="contribution.table.layers.some((l) => l.topological)"
                class="hint sec-gap-top"
              >
                ⚠ 拓扑假象：标「拓扑」的层自身零定案（自决 TP = 0），其 Δ 来自「该层作为下游开关」的级联效应
                （关闭它连带改变了下游层的执行），不代表该层自身的解决能力——解读时该 Δ 不应记在该层名下。
              </p>
              <div v-else class="hint sec-gap-top">
                <p class="flat-p">
                  该组只有全开报告（{{ contribution.table.reports }} 份），没有消融报告——贡献表需要「单层关闭」的消融报告才能逐层对比。
                </p>
                <p class="hint sec-gap-top">
                  点上方「一键测量层级贡献」：自动补跑缺失的消融（一次只关一层），跑完直接出表。
                </p>
              </div>
              <p v-if="contribution.table.missing.length && contribution.table.layers.length" class="hint sec-gap-top">
                缺失消融臂：{{ contribution.table.missing.join('、') }}（无对应报告，该层无法测量）
              </p>
            </div>
            <LEmpty v-else text="贡献尚未测量" hint="贡献表从「测评」报告派生（每层边际贡献 = 全开 Fβ − 该层关闭 Fβ）；点下方按钮自动补跑缺失的评测（全开 / 关闭决策层 / 关闭 L3 层），跑完直接出表">
              <template #action>
                <LButton variant="primary" :disabled="ablRunning" @click="autoMeasure">
                  一键测量层级贡献
                </LButton>
              </template>
            </LEmpty>
          </div>
        </LSection>

        <LSection title="优化轮次（自动评估 → 人工确认 → 执行）">
          <template #actions>
            <LButton size="sm" :loading="roundsLoading" @click="loadRounds">刷新</LButton>
          </template>
          <div class="eval-grid">
            <div>
              <div class="field">
                <div class="field-label">语言</div>
                <LSelect
                  class="field-select"
                  :options="LANG_OPTIONS"
                  :model-value="roundLang"
                  @update:model-value="roundLang = asStr($event)"
                />
              </div>
              <LButton variant="primary" :loading="roundEvaluating" @click="evaluateRound">
                自动评估
              </LButton>
              <div v-if="roundEvalResult" class="sec-gap-top">
                <div v-if="roundEvalResult.action === 'round_proposed'" class="l-banner">
                  轮次 #{{ roundEvalResult.round!.id }} 已提案：{{ roundEvalResult.round!.reason }}
                </div>
                <div v-else class="l-banner">
                  <div>无需开轮</div>
                  <div v-for="(r, i) in roundEvalResult.reasons" :key="i" class="hint">{{ r }}</div>
                </div>
              </div>
            </div>
            <div>
              <p v-if="roundsLoading" class="hint">加载中…</p>
              <LTable :columns="roundCols" :rows="rounds" compact>
                <template #col-status="{ row }">
                  <LTag :tone="roundStatusTone(row.status)">{{ row.status }}</LTag>
                </template>
                <template #col-reason="{ row }">
                  <div>{{ row.reason }}</div>
                  <div class="hint">{{ roundActionsLabel(row) }}</div>
                </template>
                <template #col-ops="{ row }">
                  <span class="ops-row">
                    <LButton
                      v-if="row.status === 'proposed'"
                      size="sm"
                      variant="primary"
                      title="确认后进入「已确认」状态：下一步可「执行」（应用优化动作）或「拒绝」；执行完成后点「报告」查看本轮完整结果与执行后测评证据"
                      :loading="actingRoundId === row.id"
                      @click="confirmRound(row.id)"
                    >
                      确认
                    </LButton>
                    <LButton
                      v-if="row.status === 'proposed'"
                      size="sm"
                      :loading="actingRoundId === row.id"
                      @click="rejectRound(row.id)"
                    >
                      拒绝
                    </LButton>
                    <LButton
                      v-if="row.status === 'confirmed'"
                      size="sm"
                      variant="primary"
                      :loading="actingRoundId === row.id"
                      @click="executeRound(row.id)"
                    >
                      执行
                    </LButton>
                    <LButton size="sm" @click="viewRoundReport(row.id)">
                      报告
                    </LButton>
                    <span v-if="row.status === 'completed' || row.status === 'failed'" class="hint">
                      {{ roundResultSummary(row) }}
                    </span>
                  </span>
                </template>
              </LTable>
            </div>
          </div>
          <!-- 轮次报告：内联展开面板（不占用弹窗配额） -->
          <div v-if="roundReportVisible" class="round-report sec-gap-top">
            <div class="round-report-h">
              <h4 class="sec-t">轮次 #{{ roundReport?.round.id ?? '' }} 报告</h4>
              <LButton variant="ghost" size="sm" @click="roundReportVisible = false">收起</LButton>
            </div>
            <p v-if="roundReportLoading" class="hint">加载中…</p>
            <template v-else-if="roundReport">
              <div class="l-banner round-report-banner">
                <LTag :tone="roundStatusTone(roundReport.round.status)">{{ roundReport.summary }}</LTag>
              </div>
              <div class="hint sec-gap-top">
                开轮原因：{{ roundReport.round.reason }}
              </div>
              <LTable :columns="roundActionCols" :rows="roundReport.actions" compact>
                <template #col-summary="{ row }">
                  <div>{{ row.summary }}</div>
                  <div v-if="row.job" class="hint">
                    作业 #{{ row.job.id }}（{{ row.job.status }}）
                    <template v-if="row.job.result">
                      ：{{ JSON.stringify(row.job.result).slice(0, 160) }}
                    </template>
                  </div>
                </template>
              </LTable>
              <div v-if="roundReport.evidence?.length" class="hint sec-gap-top">
                证据：{{ roundReport.evidence.join('；') }}
              </div>
              <div v-if="roundReport.eval_after" class="l-banner sec-gap-top">
                执行后测评：{{ roundReport.eval_after.arm }} Fβ = {{ roundReport.eval_after.f_beta }}（报告 {{ roundReport.eval_after.report_id }}）
              </div>
              <div v-else class="hint sec-gap-top">
                执行后测评证据不可用（测评服务不可达或尚无新报告）
              </div>
            </template>
          </div>
        </LSection>
      </div>

      <!-- ═══════════════ 端点管理（Providers N01–N04） ═══════════════ -->
      <div v-if="activeTab === 'providers'">
        <ProvidersPanel />
      </div>

      <!-- ═══════════════ 可观测（§7） ═══════════════ -->
      <div v-if="activeTab === 'observability'">
        <ObservabilityPanel />
      </div>
    </div>
  </div>
</template>

<style scoped>
.evolution-center {
  padding: var(--space-3) var(--space-4);
}
/* 闭环导览条（T2-1） */
.evo-guide {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  margin-bottom: var(--space-3);
}
.evo-steps {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex: 1;
  min-width: 320px;
}
.evo-step {
  cursor: pointer;
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
  background: var(--surface);
  color: var(--muted);
  font-size: var(--fs-sm);
  line-height: var(--lh-ui);
  padding: var(--space-1) var(--space-2);
}
.evo-step.is-done { color: var(--text-2); }
.evo-step.is-current {
  color: var(--accent);
  border-color: var(--accent);
  font-weight: 600;
}
.evo-step-arrow { color: var(--muted); }
.evo-guide-hint {
  font-size: var(--fs-sm);
  color: var(--warn-ink, var(--warn));
  white-space: nowrap;
}
.evo-tabs { margin-bottom: var(--space-3); }
/* 表单字段布局 */
.field { margin-bottom: var(--space-3); }
.field-label {
  display: block;
  margin-bottom: var(--space-1);
  font-size: var(--fs-sm);
  color: var(--muted);
}
.field-select { width: 100%; }
.field-select-narrow { width: 120px; }
.field-select-wide { max-width: 420px; }
.field-inline {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
}
.btn-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}
.ops-row {
  display: inline-flex;
  align-items: center;
  gap: var(--space-1);
}
.sec-gap { margin-bottom: var(--space-2); }
.sec-gap-top { margin-top: var(--space-2); }
.flat-p { margin: 0; }
.eval-grid {
  display: grid;
  grid-template-columns: 360px 1fr;
  gap: var(--space-3);
  margin-bottom: var(--space-3);
}
.stack-col {
  display: grid;
  gap: var(--space-3);
}
.hint {
  font-size: var(--fs-sm);
  color: var(--muted);
}
.job-err {
  color: var(--danger);
  font-size: var(--fs-ui);
  margin: var(--space-1) 0 0;
  word-break: break-all;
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
.delta-up { color: var(--ok); }
.delta-down { color: var(--danger); }
.findings {
  margin: 0 0 var(--space-2);
  padding-left: var(--space-5);
  font-size: var(--fs-ui);
  line-height: var(--lh-body);
}
.l-area {
  display: block;
  width: 100%;
  box-sizing: border-box;
  margin-top: var(--space-2);
  padding: var(--space-2);
  font: inherit;
  font-size: var(--fs-ui);
  color: var(--text);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
  resize: vertical;
}
.jsonl-pre {
  max-height: 120px;
  overflow: auto;
  white-space: pre-wrap;
  margin: var(--space-2) 0 0;
  font-family: var(--font-mono);
  font-size: var(--fs-xs);
}
/* 消融计划时间线 */
.l-timeline {
  list-style: none;
  margin: 0;
  padding: 0 0 0 var(--space-4);
  border-left: 2px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}
.l-timeline li {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}
/* 轮次报告内联面板 */
.round-report {
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  background: var(--surface-2);
  padding: var(--space-3);
}
.round-report-h {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}
.round-report-h .l-btn { margin-left: auto; }
.round-report-banner { margin-bottom: var(--space-2); }
</style>