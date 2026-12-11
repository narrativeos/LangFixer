// 前端类型（与 shared-model 对齐）：反思中心
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

// ─────────────────────────── 反思中心（P1） ───────────────────────────

/** 反馈统计（按来源层 / 规则 id 聚合） */
export interface ReflectionStat {
  source: string
  rule_id?: string | null
  adopted: number
  rejected: number
  last_at?: string
}

/** 测评证据：单层归因摘要 */
export interface ReflectionEvalLayer {
  name: string
  n_pred?: number
  f_beta?: number
  tp_overlap?: number
  fp_overlap?: number
  recall_share?: number
  gate_f1?: number | null
}

/** 测评证据（从测评中心最近报告提取；缺失 = 测评服务不可达） */
export interface ReflectionEvalEvidence {
  report_id: string
  benchmark?: string
  arm?: string
  f_beta?: number
  llm_reach?: number | null
  layers?: ReflectionEvalLayer[]
}

/** 可执行建议（P2 训练中心消费） */
export interface ReflectionCenterSuggestion {
  /** lexicon_condition / rule_tune / l3_sample / llm_arm */
  kind: string
  target: string
  summary: string
  evidence?: string[]
  payload?: Record<string, unknown>
  priority?: number
}

/** 反思报告（一次「生成反思报告」的完整产出） */
export interface ReflectionCenterReport {
  lang: string
  created_at: string
  feedback_total?: number
  stats?: ReflectionStat[]
  findings?: string[]
  eval_evidence?: ReflectionEvalEvidence | null
  suggestions?: ReflectionCenterSuggestion[]
}

/** 反思报告列表行 */
export interface ReflectionReportSummary {
  id: number
  lang: string
  created_at: string
  n_suggestions: number
}

/** 反思报告详情（完整 JSON 产出） */
export interface ReflectionReportFull {
  id: number
  lang: string
  created_at: string
  report: ReflectionCenterReport
}

/** 建议队例行（带状态机：pending / applied / consumed / dismissed） */
export interface ReflectionSuggestionRow {
  id: number
  report_id: number
  lang: string
  kind: string
  target: string
  summary: string
  payload?: Record<string, unknown>
  evidence?: string[]
  priority?: number
  status: string
  status_at?: string | null
  created_at: string
}

/** POST /gec/reflect/run 请求 */
export interface ReflectRunRequest {
  lang: string
  include_eval?: boolean
  eval_report_id?: string | null
}

/** POST /gec/reflect/run 响应 */
export interface ReflectRunResponse {
  id: number
  report: ReflectionCenterReport
  suggestion_ids: number[]
}
