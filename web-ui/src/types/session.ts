// 前端类型（与 shared-model 对齐）：学习会话 / 错题本 / 复习队列
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

export interface SessionMeta {
  session_id: string
  lang: string
  status: string
  created_at: string
  /** 学习者画像：母语（用户自报；讲解 prompt 注入用） */
  native_language?: string | null
  /** 学习者画像：自评 CEFR（A1-C2；讲解模板缺省档位） */
  cefr?: string | null
}

export interface ErrorHistoryEntry {
  lang: string
  error_type: string
  occurred_at: string
}

export interface SessionRecord {
  meta: SessionMeta
  history: ErrorHistoryEntry[]
  error_type_counts: Record<string, number>
}

/** 错题本条目（Phase 2 学习扩展：用户采纳确认的错误；同型同原文同修正聚合） */
export interface Mistake {
  id: number
  session_id: string
  lang: string
  error_type: string
  original: string
  correction: string | null
  /** 句级上下文（服务端从原文按错误 span 提取） */
  sentence: string
  /** 最近一次发生时间 */
  created_at: string
  /** 出现次数（聚合） */
  count: number
  /** 掌握度状态：new（未复习过）/ reviewing（复习中）/ mastered（已掌握） */
  mastery_status?: string | null
  /** 下次复习时间（SQLite datetime；已掌握为 null） */
  next_review_at?: string | null
  /** 出现该错题的会话数（仅全局错题本视图返回；会话级视图无此字段） */
  sessions_seen?: number | null
}

/** FSRS 复习评分（四键，Anki 同款）：忘了 / 有点难 / 记住了 / 很轻松 */
export type ReviewRating = 'again' | 'hard' | 'good' | 'easy'

/** 会话习惯性错误分析结果 */
/** 统一错误画像（Phase 3）：错题本与习惯性错误分析是同一投影的两个视图。
 *  basis = confirmed（确认错误为准）/ detected（旧会话回退检测记录） */
export interface SessionAnalysis {
  session_id: string
  basis: string
  total_errors: number
  type_distribution: Record<string, number>
  habitual: HabitualErrorType[]
  top_corrections: TopCorrection[]
  mastery_summary?: MasterySummary | null
}

export interface MasterySummary {
  confirmed: number
  new: number
  reviewing: number
  mastered: number
}

export interface HabitualErrorType {
  error_type: string
  count: number
  ratio: number
  is_dominant: boolean
  examples: string[]
}

export interface TopCorrection {
  from: string
  to: string
  count: number
}

/** POST /gec/explain 响应 */
export interface ExplainResponse {
  explanation: string
  exercises: string
  model: string
  template_version: string
  template: string
}
