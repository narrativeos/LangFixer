// 前端类型（与 shared-model 对齐）：统一反馈 + 反思流程 / 采纳三分支
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

import type { ErrorItem } from './detect'

/** 采纳 → 规则分支：规则构建成功（默认停用，检测页可快捷启用/停用） */
export interface AdoptRuleResult {
  via: 'rule'
  message: string
  rule: {
    id: string
    wrong: string
    right: string
    /** 当前开关状态（构建成功时恒为 false = 默认停用） */
    enabled: boolean
    /** true = 新创建；false = 示例已存在于该规则 */
    created: boolean
  }
}

/** 采纳 → 知识分支：规则构建失败，知识候选（未落库，等待用户保留/放弃） */
export interface AdoptKnowledgeResult {
  via: 'knowledge'
  message: string
  knowledge: {
    text: string
    error_type: string
    correction: string
  }
}

/** 采纳 → anomaly 分支：AI 污染「确认污染」后的模式蒸馏结果
 *  accepted=true：新模式过金集门槛，已写回词表（检测器重建后即时生效）；
 *  accepted=false：蒸馏失败/未过门槛，降级知识候选（knowledge 字段，用户保留/放弃） */
export interface AdoptAnomalyResult {
  via: 'anomaly'
  message: string
  anomaly: {
    pattern: { pattern: string; strong: boolean; note: string } | null
    accepted: boolean
    gate?: {
      compiles: boolean
      matches_instance: boolean
      fp_negatives: string[]
      tp_positives: number
      total_positives: number
      accepted: boolean
      reason: string
    } | null
    rule_id: string
    reason?: string
    created?: boolean
  }
  /** 蒸馏未沉淀时的知识候选（与知识分支同构） */
  knowledge?: {
    text: string
    error_type: string
    correction: string
  }
}

/** LLM 兜底结果「采纳」响应（规则分支 / 知识分支 / anomaly 蒸馏分支） */
export type AdoptResult = AdoptRuleResult | AdoptKnowledgeResult | AdoptAnomalyResult

// ─────────────────────────────────────────────────────────────────────────────
// 统一反馈 + 反思流程（/gec/feedback*；桌面端 invoke error_feedback 等）
// ─────────────────────────────────────────────────────────────────────────────

/** 反思建议类型（前端渲染为一键按钮，经 /gec/feedback/action 执行） */
export type ReflectionSuggestionKind =
  | 'disable_rule'
  | 'exclude_word'
  | 'remove_example'
  | 'remove_knowledge'
  | 'l3_negative'
  | 'retrain'
  | 'view_rule'

/** 反思建议（可执行） */
export interface ReflectionSuggestion {
  kind: ReflectionSuggestionKind
  label: string
  payload: Record<string, unknown>
}

/** 反思报告（放弃检测结果后的偏差诊断） */
export interface ReflectionReport {
  /** 判断来源层（rule / knowledge / decision / feature / statistical / llm） */
  source: string
  /** 具体对象（规则 id / 知识条目 / 模型层名） */
  subject: string
  /** 一句话诊断：偏差从哪来 */
  diagnosis: string
  /** 证据列表 */
  evidence: string[]
  /** 可执行建议 */
  suggestions: ReflectionSuggestion[]
  /** LLM 深度反思（可选；配置 LLM 后追加） */
  llm_analysis?: string
}

/** 统一反馈响应（采纳 / 放弃；全部来源层） */
export interface FeedbackResponse {
  action: 'adopt' | 'reject'
  message: string
  /** adopt：实际走的路径（rule / knowledge / anomaly / confirm） */
  via?: string
  rule?: { id: string; wrong?: string; right?: string; enabled?: boolean; created?: boolean }
  knowledge?: { text: string; error_type: string; correction: string }
  anomaly?: {
    pattern: { pattern: string; strong: boolean; note: string } | null
    accepted: boolean
    gate?: { reason: string } | null
    rule_id: string
    reason?: string
    created?: boolean
  }
  /** reject：白名单词 ID */
  word_id?: number
  /** reject：反思报告（诊断 + 证据 + 可执行建议） */
  reflection?: ReflectionReport
  /** LLM 深度反思是否可用（可进一步调 /gec/feedback/reflect-llm） */
  llm_reflect_ready?: boolean
  /** adopt：此类错误累计被采纳次数（含本次；>1 = 同一错误再次确认） */
  adopt_count?: number
}

/** 学习统计（D1）：近 N 天逐日采纳/复习事件 + 窗口内评分分布 + 全时累计 */
export interface LearningStats {
  /** 逐日序列（旧 → 新，缺失日补 0） */
  days: { date: string; adopted: number; reviewed: number }[]
  /** 窗口内复习评分分布（again / hard / good / easy） */
  rating_counts: { rating: string; count: number }[]
  total_adopted: number
  total_reviewed: number
}

/** 反馈统计（按来源层 / 规则聚合；反馈历史面板用） */
export interface FeedbackStats {
  source: string
  rule_id?: string
  adopted: number
  rejected: number
  last_at: string
}

/** 反馈日志明细 */
export interface FeedbackLogEntry {
  id: number
  lang: string
  source: string
  rule_id?: string
  error_type: string
  original: string
  correction: string
  action: 'adopt' | 'reject'
  reason: string
  created_at: string
}

/** 反馈历史（设置界面「反馈历史」面板） */
export interface FeedbackHistory {
  lang: string
  stats: FeedbackStats[]
  recent: FeedbackLogEntry[]
}

/** LLM 深度反思结果 */
export interface ReflectLlmResult {
  llm_analysis: string
  model: string
  template: string
}
