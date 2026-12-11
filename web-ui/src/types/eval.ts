// 前端类型（与 shared-model 对齐）：测评中心 / 离线臂
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

// ─────────────────────────────────────────────────────────────────────────────
// 测评中心（进化中心 P0：层级归因 + 消融 + A/B + 漏斗）
// ─────────────────────────────────────────────────────────────────────────────

/** 发起评测请求（POST /gec/eval/run 透传） */
export interface EvalRunRequest {
  /** mucgec / cscd / nacgec / jfleg */
  benchmark: string
  /** 子集过滤（cscd: cscd/sig15/med/law；jfleg: dev/test） */
  split?: string | null
  /** 纠错模型臂（prompts/models.json 注册表 id；current = 不切换） */
  arm?: string
  /** capability = 强制 LLM（层级能力上限）；funnel = 自然级联（LLM 触达率） */
  mode?: 'capability' | 'funnel'
  /** 消融：临时关闭某层（{"decision": false} / {"l3": false}） */
  ablation?: { decision?: boolean; l3?: boolean; knowledge?: boolean } | null
  /** 句数上限（缺省 = 全量） */
  subset?: number | null
  seed?: number
  workers?: number
  /** 清空该配置的逐句缓存重跑 */
  fresh?: boolean
  /** 第三批：同批多臂共用的批次 id（冒烟策略批次锁） */
  batch_id?: string | null
  /** 冒烟策略（同批次内锁定；换策略 = 新批次） */
  smoke_policy?: 'smoke_then_full' | 'smoke_only' | 'full'
  /** 冒烟抽样量（缺省 = 服务端 SMOKE_N） */
  smoke_subset?: number | null
}

/** 评测任务进度（GET /gec/eval/job/:id） */
export interface EvalJob {
  id: string
  status: 'pending' | 'running' | 'done' | 'error'
  config?: {
    llm_model_id?: string
    llm_model?: string
    llm_enabled?: boolean
    decision_enabled?: boolean
    l3_enabled?: boolean
    knowledge_enabled?: boolean
    embedding_configured?: boolean
    /** provider 臂（provider:<identity>[@实例]）解析出的端点信息 */
    provider?: {
      identity: string
      endpoint_id: string
      fingerprint: string
      arm_name: string
    } | null
    dataset?: { name: string; version: string; digest: string }
    scorer?: Record<string, unknown>
  } | null
  progress: { done: number; total: number; phase?: 'smoke' | 'full' }
  report_id?: string | null
  error?: string | null
  created_at: string
  done_at?: string
  warnings?: string[]
}

/** 层级归因行（报告内 layers 值） */
export interface EvalLayerStats {
  n_pred: number
  tp_strict: number
  p_strict: number
  r_strict: number
  f_beta: number
  tp_overlap: number
  r_overlap: number
  fp_strict: number
  fp_overlap: number
  gate: { tp: number; fp: number; fn: number; tn: number; precision: number; recall: number; f1: number }
  recall_share: number
  attributed_gold: number
}

/** 报告详情（GET /gec/eval/report/:id） */
export interface EvalReport {
  id: string
  ts: string
  benchmark: string
  split?: string | null
  lang: string
  beta: number
  arm: string
  mode: string
  ablation?: { decision?: boolean; l3?: boolean; knowledge?: boolean } | null
  config?: EvalJob['config']
  sentences: { total: number; ok: number; failed: number }
  n_sentences: number
  n_gold_sentences: number
  n_gold_edits: number
  overall: Omit<EvalLayerStats, 'recall_share' | 'attributed_gold'>
  layers: Record<string, EvalLayerStats>
  funnel: {
    llm_calls?: number
    llm_calls_per_100?: number
    llm_reach: number
    avg_llm_ms: number
    cumulative: { prefix: string; resolved: number; rate: number }[]
  }
  /** 数据集封存物（registry 解析；digest = gold 指纹，E5 对比门） */
  dataset?: {
    name: string
    version: string
    digest: string
    /** possible = 该数据集可能含目标 provider 的产出（E3 污染标注） */
    provider_contamination?: string | null
    n_gold_edits?: number
  }
  /** provider 臂报告附端点实调摘要；普通臂 = null */
  provider?: {
    identity: string
    endpoint_id: string
    fingerprint: string
    arm_name: string
    latency_ms_p50?: number | null
    latency_ms_p95?: number | null
    smoke_passed?: boolean
  } | null
  /** E3 缺口标注：实调失败/无法映射的句 */
  provider_gaps?: { count: number; sentence_ids: string[] }
  batch_id?: string | null
  smoke_policy?: string
  smoke_only?: boolean
  /** 原始输出封存（逐句缓存文件名；打分器修正只重打分不回刷） */
  cache_file?: string
  report_md?: string
}

/** 报告列表行（GET /gec/eval/reports） */
export interface EvalReportSummary {
  id: string
  ts: string
  benchmark: string
  split?: string | null
  arm: string
  mode: string
  ablation?: { decision?: boolean; l3?: boolean; knowledge?: boolean } | null
  n_sentences?: number
  n_gold_edits?: number
  f_beta?: number
  p_strict?: number
  r_strict?: number
  llm_reach?: number
  version?: string | null
  digest?: string | null
  contamination?: string | null
  fingerprint?: string | null
  latency_ms_p95?: number | null
  gaps?: number | null
  smoke_only?: boolean | null
  superseded_by?: string | null
}

/** GET /gec/eval/compare 并排行（C03 provider 矩阵；E5 门在 400 里报） */
export interface EvalCompareEntry {
  id: string
  benchmark: string
  split?: string | null
  arm: string
  mode: string
  version?: string | null
  digest: string
  n_gold_edits?: number
  f_beta?: number
  p_strict?: number
  r_strict?: number
  contamination?: string | null
  fingerprint?: string | null
  latency_ms_p95?: number | null
  smoke_only?: boolean | null
  /** current 臂 = 基线 */
  baseline?: boolean
  /** 相对基线的严格键增量（keys 侧文件缺失时三项为 null） */
  incremental_recall?: number | null
  incremental_recall_n?: number
  incremental_fp?: number | null
  consistency?: number | null
}

/** GET /gec/eval/compare 响应 */
export interface EvalCompareResponse {
  comparable: boolean
  digest: string
  reports: EvalCompareEntry[]
}

/** GET /gec/eval/layers 响应（各层贡献度报告：api-server 直读报告档案，
 *  不依赖 Python 测评服务；`skipped` = 档案内非报告 / 损坏文件的跳过条数） */
export interface EvalLayersResponse {
  dir: string
  reports: EvalReport[]
  skipped: number
}

// ─────────────────────── 离线臂（文件臂，docs/EVAL_PROVIDERS.md §9） ───────────────────────

/** POST /gec/eval/offline/export 响应：任务包落盘位置（服务端路径，UI 只展示） */
export interface OfflineExportResult {
  orun_id: string
  n_samples: number
  task_docx: string
  task_manifest: string
}

/** POST /gec/eval/offline/ingest 响应：回收解析摘要 */
export interface OfflineIngestResult {
  orun_id: string
  vendor: string
  artifact_sha256: string
  n_proposals: number
  downgraded: number
  unattributed: number
  /** 锚点对齐窗口命中 n_windows/n_samples */
  windows: string
  arm: string
}

/** GET /gec/eval/offline/runs 台账条目（键 = orun_id） */
export interface OfflineRun {
  benchmark: string
  split?: string | null
  version: string
  digest: string
  n_samples: number
  exported_at: string
  dir: string
  vendors: Record<
    string,
    {
      artifact_sha256: string
      sealed: string
      ingested_at: string
      cache_file: string
      endpoint_fp: string
      parser_version: string
      n_proposals: number
      downgraded: number
      unattributed: number
      format_revisions: number
    }
  >
}
