// 前端类型（与 shared-model 对齐）：可观测性：request_summary 账本只读面
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

// ── §7 可观测性（DETECT_PIPELINE.md）：request_summary 账本只读面 ────────────

/** dropped 账本四桶（丢弃的检出，按归属原因分） */
export interface ObservabilityDropped {
  ownership: number
  pii_mask: number
  out_of_range: number
  out_of_scope: number
}

/** GET /gec/observability/alerts — 24h 窗口两路告警 */
export interface ObservabilityAlerts {
  window_hours: number
  integrity: { lossy_rows: number; triggered: boolean }
  quality: {
    analyze_rows: number
    fallback_sum: number
    error_sum: number
    fallback_ratio: number
    partial_empty_runs: number
    triggered: boolean
  }
}

/** GET /gec/observability/summary?days=N 行（day × 规则指纹聚合） */
export interface ObservabilityDayRow {
  day: string
  rules_fingerprint: string
  requests: number
  coverage_avg: number | null
  sentences_reviewed_rate: number | null
  unavailable_rate: number
  cache_hit_rate: number
  history_reuse_rate: number
  dropped: ObservabilityDropped
  /** 段级完成块数 ≈ LLM 出站调用数（预算层执行代理指标） */
  llm_calls: number
  chunks_total: number
  p95_total_ms: number | null
}

/** GET /gec/observability/sources?lang= 行（线上 source 归因：反馈日志按来源聚合；
 *  provider:<身份> 已坍缩到身份层，rule 的 rule_id 细分已坍缩到层） */
export interface ObservabilitySourceRow {
  source: string
  adopted: number
  rejected: number
  last_at: string
}

export interface ObservabilitySourcesResponse {
  lang: string
  rows: ObservabilitySourceRow[]
}
