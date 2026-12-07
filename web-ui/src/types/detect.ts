// 前端类型（与 shared-model 对齐）：检测 / 差错 / 规则 / 归因（与 gec-core 对齐）
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

import type { KnowledgeSourceRef } from './knowledge'

// 与 shared-model 对齐的前端类型

export interface SuggestionItem {
  text: string
  score: number
}

export interface ErrorItem {
  lang: string
  error_type: string
  confidence: number
  span: [number, number]
  original: string
  correction: string | null
  message: string
  /** 规则分类（spelling / grammar / typography / style） */
  category?: string
  /** 规则唯一标识（词表 rules[].id） */
  rule_id?: string
  /** 多个候选修正（按 score 降序） */
  suggestions?: SuggestionItem[]
  /** W3C ITS 2.0 问题类型 */
  issue_type?: string
  /** 错误来源引擎（rule / statistical / decision / knowledge / feature / llm）；
   *  LLM 兜底层产出标记为 "llm"，L3 特征模型产出标记为 "feature" */
  source?: string
  /** 除 `source`（最终产出层）外，其他也独立命中过同一错误的层
   *  （多层共识 = 更强的可信信号，前端展示「多层共识」徽章） */
  also_found_by?: string[]
}

/** 层级贡献报告（与 gec-core `LayerReport` 对齐；本次检测实际参与的每层一条） */
export interface LayerReport {
  /** 层名：rule / decision / knowledge / feature / llm / statistical */
  layer: string
  /** 层状态：ran（执行并合并）/ decided（特征模型定案）/ abstained（弃权）/
   *  unavailable（服务失败已回退）/ skipped（被评估但未执行，如 LLM 未触发） */
  status: string
  /** 该层检出的错误条数 */
  found: number
}

/** 检测各阶段计时（毫秒；与 gec-core `DetectTimings` 对齐）
 *  ①/②/③-F 并行执行，各阶段之和 ≠ total_ms（total 为整链 wall time） */
export interface DetectTimings {
  /** ① 规则检测（NLP 服务调用 + 本地规则匹配） */
  rule_ms: number
  /** ① 中 NLP 服务调用耗时（null = 纯本地检测） */
  nlp_ms?: number | null
  /** NLP 预热（冷启动）耗时：仅启动 / 配置重建后首次 NLP 调用非空 */
  nlp_warmup_ms?: number | null
  /** ② 决策模型 */
  decision_ms?: number | null
  /** ③-F L3 特征模型（仅 level 3 且非 force_llm） */
  l3_ms?: number | null
  /** ②.5 知识向量召回 */
  recall_ms?: number | null
  /** ③ LLM 兜底 */
  llm_ms?: number | null
  /** 本次检测总耗时 */
  total_ms: number
}

/** 检测管线阶段事件（与 gec-core `progress::StageEvent` 序列化格式对齐；分阶段进度条数据面） */
export type StageEvent =
  | { kind: 'start'; stages: string[] }
  | { kind: 'stage'; stage: string; status: 'ran' | 'partial' | 'unavailable' | 'skipped'; ms: number | null }
  | { kind: 'chunk_begin'; stage: string; chunk: number; total: number }
  | {
      kind: 'chunk_end'
      stage: string
      chunk: number
      total: number
      ok: boolean
      ms: number
    }
  | {
      /** 句表（块矩阵数据面）：全文一次性切句结果；origins 与 spans 等长同序，
       *  标注每个右边界的切分来源（块矩阵视图的块行标签） */
      kind: 'units'
      spans: [number, number][]
      origins: ('punct' | 'marker' | 'pause' | 'fallback')[]
    }
  | { kind: 'end'; total_ms: number }

/** GET /gec/detect/progress 响应：事件快照；found=false = 后端尚未登记 / 条目已回收 */
export interface DetectProgress {
  found: boolean
  finished: boolean
  events: StageEvent[]
}

/** 检测响应（API / Tauri 返回；含决策模型弃权信号 + 各阶段计时） */
/** 检测结果质量自描述（与 gec-core `QualityReport` 对齐；回放结果不返回） */
export interface QualityReport {
  /** "full" | "partial" | "degraded" */
  status: string
  /** 已复查块 / 总块（全文路径恒 1；缺省 = 未核算） */
  coverage?: number
  /** 所有权图空洞字节（必须恒 0；异常即完整性回归告警） */
  unowned_chars: number
  /** 降级原因（如 "decision_unavailable" / "llm_partial" / "coverage:0.85"） */
  degraded_reasons?: string[]
}

/** 段级（预算块）执行摘要（与 gec-core `ChunkStats` 对齐；回放不返回） */
export interface ChunkStats {
  /** "single"（全文单发）| "chunked"（预算块） */
  mode: string
  total: number
  done: number
  /** 网络/服务失败的块数（未复查） */
  failed: number
  /** 响应成功但解析失败的块数（同样未复查） */
  parse_failed: number
}

/** 句级执行摘要（与 gec-core `SentenceStats` 对齐；回放不返回） */
export interface SentenceStats {
  total: number
  /** 已被某复查层覆盖的句数 */
  reviewed: number
}

/** 检测时版本向量（仅实际检测返回；与后端 version JSON 对齐） */
export interface DetectVersion {
  rules_fingerprint: string
  model_version?: string | null
  splitter: string
}

export interface DetectResponse {
  errors: ErrorItem[]
  /** 决策模型是否弃权（仅决策层启用时有意义） */
  decision_abstained?: boolean
  /** 各阶段计时（缓存命中等未实际检测时不返回） */
  timings?: DetectTimings
  /** 本次结果来自历史复用（同文本 + 参数一致 + 无 LLM 的近期记录） */
  from_history?: boolean
  /** 本次结果命中 LRU 缓存回放（同文本 + 参数一致；本次未重跑检测） */
  from_cache?: boolean
  /** LLM 兜底层实际执行且未检出错误（「LLM 复查确认干净」） */
  llm_confirmed_clean?: boolean
  /** 层级贡献摘要（前端「检测路径」；未实际检测时不返回） */
  layers?: LayerReport[]
  /** 结果质量自描述（回放 / 旧服务端无；quality ≠ full 时前端展示徽标） */
  quality?: QualityReport
  /** 切块账本（回放不返回） */
  chunks?: ChunkStats
  /** 句级账本（回放不返回） */
  sentences?: SentenceStats
  /** 检测时版本向量（规则指纹 / 决策模型 / 切块器；仅实际检测返回） */
  version?: DetectVersion
}

/** 检测 + 归因一站式响应（含决策模型弃权信号 + 各阶段计时） */
export interface AnalyzeResult {
  lang: string
  errors: AnalyzedError[]
  session_id: string
  /** 决策模型是否弃权 */
  decision_abstained?: boolean
  /** 各阶段计时 */
  timings?: DetectTimings
  /** 本次结果来自历史复用（同文本 + 参数一致 + 无 LLM 的近期记录） */
  from_history?: boolean
  /** 本次结果命中 LRU 缓存回放（同文本 + 参数一致；本次未重跑检测） */
  from_cache?: boolean
  /** LLM 兜底层实际执行且未检出错误（「LLM 复查确认干净」） */
  llm_confirmed_clean?: boolean
  /** 层级贡献摘要（前端「检测路径」；未实际检测时不返回） */
  layers?: LayerReport[]
  /** 结果质量自描述（回放 / 旧服务端无） */
  quality?: QualityReport
  /** 切块账本（回放不返回） */
  chunks?: ChunkStats
  /** 句级账本（回放不返回） */
  sentences?: SentenceStats
  /** 检测时版本向量（仅实际检测返回） */
  version?: DetectVersion
}

export interface RuleInfo {
  id: string
  category: string
  priority: number
  enabled: boolean
  description: string
  /** 该规则示例对总数（示例对经 /gec/rules/:id/examples 按需分页加载） */
  example_count: number
  /** 来源（manual / llm_distill） */
  source: string
}

/** 规则示例对（wrong → right） */
export interface RuleExample {
  id: number
  lang: string
  rule_id: string
  wrong: string
  right: string
  source: string
  created_at: string
}

/** GET /gec/rules/:id/examples 分页响应 */
export interface ExampleList {
  lang: string
  rule_id: string
  total: number
  page: number
  page_size: number
  examples: RuleExample[]
}

export interface CategoryInfo {
  id: string
  name: string
  rule_count: number
}

export interface RulesResponse {
  lang: string
  /** 满足过滤条件（category / q）的规则总数 */
  total?: number
  page?: number
  page_size?: number
  categories: CategoryInfo[]
  rules: RuleInfo[]
}

export interface ToggleResponse {
  id: string
  enabled: boolean
}

export interface CustomWord {
  id: number
  lang: string
  word: string
  reason: string
  created_at: string
}

export interface ListWordsResponse {
  lang: string
  words: CustomWord[]
}

export interface WeinerDimensions {
  locus: string
  stability: string
  controllability: string
}

export interface AttributionTrace {
  matched_rule: string
  decision_table: string
}

export interface AttributionResult {
  attribution: string
  weiner: WeinerDimensions
  remedial: string[]
  trace: AttributionTrace
  /** CEFR 难度等级（A1-C2；决策表未提供时为 'unknown'） */
  cefr?: string
  /** 知识点来源（旧版决策表 source 输出；新表不再内嵌，改用下方 sources；保留以兼容历史数据） */
  source?: string
  /** 知识源引用列表（知识库按知识点富化；同一规则/点可被多个知识源背书） */
  sources?: KnowledgeSourceRef[]
  /** 典型"错误→改正"实例（决策表 examples 输出，或知识库按知识点富化） */
  examples?: string[]
}

export interface AnalyzedError {
  error: ErrorItem
  attribution: AttributionResult | null
}

export interface DecisionTableMeta {
  lang: string
  version: string
  updated_at: string
  /** 规则行数（真实统计） */
  rule_count?: number
}

export interface DecisionTableView {
  meta: DecisionTableMeta
  raw: string
}

/** POST /gec/tables/:lang/validate 响应（dry-run 校验） */
export interface ValidateResponse {
  ok: boolean
  errors: string[]
}

/** GET /gec/tables/:lang/versions 列表项 */
export interface TableVersion {
  id: number
  lang: string
  saved_at: string
  rule_count: number
}

/** PUT /gec/rules/:lang/toggles 请求体 */
export interface PutTogglesRequest {
  toggles: Record<string, boolean>
}

/** PUT /gec/rules/:lang/toggles 响应 */
export interface PutTogglesResponse {
  lang: string
  count: number
  toggles: Record<string, boolean>
}

export const ATTRIBUTION_LABELS: Record<string, string> = {
  knowledge_gap: '知识缺口',
  habit_solidified: '习惯固化',
  rule_missing: '规则缺失',
  rule_forgotten: '规则遗忘',
  collocation_weak: '搭配薄弱',
}

export const WEINER_LABELS: Record<string, string> = {
  internal: '内源',
  external: '外源',
  stable: '稳定',
  unstable: '不稳定',
  controllable: '可控',
  uncontrollable: '不可控',
}
