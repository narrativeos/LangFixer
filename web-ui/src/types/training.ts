// 前端类型（与 shared-model 对齐）：训练中心 / 贡献与轮次
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

// ─────────────────────────── 训练中心（P2） ───────────────────────────

/** 领域池样本（互补单侧分配：每句只贡献一个标签） */
export interface PoolSample {
  sentence: string
  /** error（有错，可带修正）/ clean（干净） */
  label: string
  error_type?: string | null
  correction?: string | null
  /** feedback_adopt / feedback_reject / flywheel / augment */
  source: string
}

/** 领域池（一次构建的完整产出） */
export interface DomainPool {
  lang: string
  samples: PoolSample[]
  total: number
  error_count: number
  clean_count: number
  by_source: [string, number][]
}

/** LLM 训练数据样本（SFT 格式） */
export interface LlmTrainingSample {
  sentence: string
  error_type: string
  correction: string
}

/** LLM 训练数据（jsonl 可直接导出外部训练） */
export interface LlmTrainingData {
  lang: string
  arm: string
  samples: LlmTrainingSample[]
  jsonl: string
}

/** 训练作业行（状态机：proposed → confirmed → running → completed / failed） */
export interface TrainingJobRow {
  id: number
  /** domain_pool / l3_retrain / lexicon_condition / llm_data */
  kind: string
  lang: string
  status: string
  source_suggestion?: number | null
  payload?: Record<string, unknown>
  result?: Record<string, unknown> | null
  created_at: string
  updated_at: string
}

/** POST /gec/train/pool 响应 */
export interface TrainPoolResponse {
  job_id: number
  pool: DomainPool
}

/** POST /gec/train/llm-data 响应 */
export interface TrainLlmDataResponse {
  job_id: number
  data: LlmTrainingData
}

/** POST /gec/train/l3/retrain 响应 */
export interface TrainL3RetrainResponse {
  job_id: number
  result: Record<string, unknown>
}

/** POST /gec/train/lexicon/apply 响应 */
export interface TrainLexiconApplyResponse {
  job_id: number
  applied: { rule_id: string; word: string }[]
  skipped: number
  eval_evidence?: unknown
  suggestion_consumed: boolean
}

/** POST /gec/train/suggestion/:id/run 响应 */
export interface TrainRunSuggestionResponse {
  job_id: number
  job_kind: string
  result: Record<string, unknown>
  suggestion_consumed: boolean
}

// ─────────────────────────── P3 贡献与轮次 ───────────────────────────

/** 单层贡献（边际：全开 Fβ − 该层关闭 Fβ） */
export interface ContributionLayer {
  layer: string
  f_beta_full: number
  f_beta_ablated: number
  delta: number
  /** 该层自己定案的 TP 数（0 = 自身零定案） */
  tp_self?: number
  /** 拓扑假象：自身零定案却有大 Δ（Δ 来自下游门控效应，非该层解决能力） */
  topological?: boolean
}

/** 层级贡献表（消融 Δ 常态化） */
export interface ContributionTable {
  benchmark: string
  split?: string | null
  arm: string
  f_beta_full: number | null
  f_beta_core: number | null
  layers: ContributionLayer[]
  missing: string[]
  reports: number
}

/** POST /gec/eval/contributions 响应 */
export interface ContributionResponse {
  group: { benchmark: string; split: string | null; arm: string; mode: string }
  table: ContributionTable
}

/** 轮次动作（P2 训练作业 kind + rule_tune 人工项） */
export interface RoundAction {
  kind: string
  target: string
  reason: string
  payload?: Record<string, unknown>
}

/** 优化轮次（状态机：proposed → confirmed → running → completed/failed；proposed → rejected） */
export interface OptimizationRound {
  id: number
  lang: string
  status: 'proposed' | 'confirmed' | 'running' | 'completed' | 'failed' | 'rejected'
  reason: string
  evidence: string[]
  actions: RoundAction[]
  result?: Record<string, unknown>
  created_at: string
  updated_at: string
}

/** POST /gec/round/evaluate 响应（提案 或 「无需行动」+ 各指标离阈值差距） */
export interface RoundEvaluateResponse {
  action: 'none' | 'round_proposed'
  reasons?: string[]
  round?: OptimizationRound
}

/** 轮次报告中的动作项（附派生作业完整结果 + 一行摘要） */
export interface RoundReportAction {
  kind: string
  target: string
  reason?: string
  job_id?: number
  job?: {
    id: number
    lang: string
    kind: string
    status: string
    result?: Record<string, unknown>
    created_at: string
    updated_at: string
  } | null
  summary: string
}

/** GET /gec/round/:id/report 响应（聚合报告：背景 + 各动作完整结果 + 执行后测评证据） */
export interface RoundReport {
  round: OptimizationRound
  /** 人类可读总述（各动作一行） */
  summary: string
  n_actions: number
  n_failed: number
  actions: RoundReportAction[]
  evidence: string[]
  /** 执行后该语言最新测评报告（服务不可达 → null） */
  eval_after: {
    report_id: string
    benchmark: string
    arm: string
    f_beta: number
    llm_reach?: number | null
    layers?: unknown[]
  } | null
}
