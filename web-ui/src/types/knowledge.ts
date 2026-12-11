// 前端类型（与 shared-model 对齐）：知识库 / 资源包 / 导入管线
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

import type { AttributionResult, ErrorItem } from './detect'

// ─── 知识库（知识源注册表 + 知识点集合；与决策表分离） ───

/** 知识源引用：知识点 → 知识源的关联条目（1:N） */
export interface KnowledgeSourceRef {
  source_id: string
  /** 源内位置（如 "第一讲 冠词（Article） · 一.1 定冠词的使用"） */
  location?: string
  /** 源标题（由知识库从注册表解析回填；未知源回退 source_id） */
  title?: string
}

/** 知识源（注册表条目：仅元数据，不登记正文内容） */
export interface KnowledgeSource {
  source_id: string
  title: string
  author?: string
  edition?: string
  lang: string
  /** 许可范围：internal_test（仅内部测试）/ licensed / public */
  license_scope?: string
  /** 关联知识点数（服务端统计） */
  point_count?: number
}

/** "错误 → 改正"对 */
export interface CorrectionPair {
  wrong: string
  right: string
}

/** 知识点：语言内稳定 ID，关联 1..N 个知识源 */
export interface KnowledgePoint {
  point_id: string
  lang: string
  error_type: string
  title: string
  section?: string
  cefr?: string
  remedial?: string
  examples?: string[]
  corrections?: CorrectionPair[]
  sources?: KnowledgeSourceRef[]
}

// ---------------------------------------------------------------------------
// 知识源资源包（盘点 / 打包导出 / 导入 / 删除；一个知识源 = 一个资源包单元）
// ---------------------------------------------------------------------------

/** 盘点：某语言下该源的知识数据统计 */
export interface PackLangStats {
  lang: string
  total_points: number
  /** 该源背书的点数 */
  backed_points: number
  /** 仅该源背书（删除资源包时整体删除）的点数 */
  exclusive_points: number
  /** 还被其他源背书（删除时只剥离引用）的点数 */
  shared_points: number
}

/** 盘点：该源在决策表中标记（_meta 溯源）的规则行统计 */
export interface PackRuleStats {
  lang: string
  total_rules: number
  tagged_rules: number
}

/** 盘点：未发布导入会话摘要 */
export interface PackStagingBrief {
  status: string
  chunks_total: number
  chunks_done: number
  staged_points: number
}

/** 资源包盘点（删除前确认预览 + 导出组成清单） */
export interface PackSummary {
  source: KnowledgeSource
  langs: PackLangStats[]
  total_points: number
  rules: PackRuleStats[]
  aux_points_present: boolean
  aux_index_present: boolean
  staging?: PackStagingBrief | null
}

/** 资源包组件：某语言归因决策表整表快照（JDM，规则行带 _id/_meta 溯源） */
export interface PackDecisionTable {
  lang: string
  jdm: unknown
}

/** 知识源资源包（自描述单文件归档） */
export interface ResourcePack {
  format: string
  format_version: number
  exported_at: string
  checksum: string
  source: KnowledgeSource
  components: {
    knowledge_points: KnowledgePoint[]
    staging?: unknown
    /** 含该源标记规则行的各语言决策表快照（每语言一项） */
    decision_tables?: PackDecisionTable[]
    /** 该源条目（entry.source_id 归属标记过滤后的决策数据） */
    aux_points?: unknown
    aux_index?: unknown
  }
}

/** 导入报告（知识数据 + 规则 + 决策数据 + 草稿恢复） */
export interface PackImportResponse {
  knowledge: {
    source_id: string
    source_added: boolean
    points_endorsed: number
    points_created: number
    points_skipped: number
  }
  table_installed: boolean
  rules_replaced: number
  rules_added: number
  aux_written: number
  staging_restored: boolean
}

/** 删除报告（知识数据 + 规则摘除 + 决策数据 + 草稿） */
export interface PackCleanResponse {
  knowledge: {
    source_id: string
    source_removed: boolean
    refs_detached: number
    points_removed: number
    orphans_kept: number
  }
  rules_removed: number
  aux_removed: number
  staging_removed: boolean
}

/** 导出结果：zip 压缩包（浏览器直接下载 / 桌面端写盘返回保存地址） */
export interface PackExportResult {
  filename: string
  size_bytes: number
  /** 桌面端：zip 写盘的完整文件地址 */
  file_path?: string
  points?: number
  has_table?: boolean
  has_aux?: boolean
  has_staging?: boolean
}

// ---------------------------------------------------------------------------
// 知识源导入管线（一键导入：挖掘 → 草稿区 → 归并预览 → 发布）
// ---------------------------------------------------------------------------

/** 导入会话状态：running 挖掘中 / mined 挖掘完成待审 / failed 熔断或中断 */
export type IngestStatus = 'running' | 'mined' | 'failed'

/** 导入会话摘要（列表展示） */
export interface IngestSessionSummary {
  source_id: string
  title: string
  lang: string
  chunks_total: number
  chunks_done: number
  chunks_failed: number
  staged_points: number
  error_count: number
  created_at: string
  status: IngestStatus
  /** 规则草稿数（0 = 未派生） */
  rule_drafts?: number
  /** 规则派生状态：'' 未派生 / running / mined / failed */
  rules_status?: string
}

/** 抽取草稿点（agent 产物，尚未分配 point_id） */
export interface DraftPoint {
  error_type: string
  title: string
  section?: string
  remedial?: string
  cefr?: string
  examples?: string[]
  corrections?: CorrectionPair[]
  location?: string
  /** agent 指定的既有匹配点（如 article.3）：存在则只追加背书 */
  match_point_id?: string
}

/** 导入会话详情 */
export interface IngestSessionDetail {
  source: KnowledgeSource
  chunks_total: number
  chunks_done: number
  chunks_failed: number
  created_at: string
  drafts: { seq: number; draft: DraftPoint; staged_at: string }[]
  errors: string[]
  status: IngestStatus
  /** 归因规则草稿（决策表候选） */
  rule_drafts: { seq: number; draft: DraftRule; staged_at: string }[]
  /** 规则派生状态：'' 未派生 / running / mined / failed */
  rules_status: string
  rules_total: number
  rules_done: number
  rules_errors: string[]
}

/** 归因规则草稿（语义级；JDM 行由宿主生成） */
export interface DraftRule {
  error_type: string
  novice?: boolean | null
  min_confidence?: number | null
  attribution: string
  weiner_locus?: string
  weiner_stability?: string
  weiner_controllability?: string
  cefr?: string
  remedial: string
}

/** 规则归并计划行（new 新增 / replace 本源替换 / conflict 跳过） */
export interface RulePlanRow {
  rule_id: string
  action: 'new' | 'replace' | 'conflict'
  row: Record<string, unknown>
}

/** 规则归并计划（发布预览） */
export interface RulePlan {
  lang: string
  rows: RulePlanRow[]
  new: number
  replaced: number
  conflicts: number
}

/** 文档解析预览（书本文件上传预检） */
export interface ParsedDocPreview {
  format: string
  title: string
  author: string
  lang_hint: string
  char_count: number
  warnings: string[]
  suggested_source_id: string
  chapters: { index: number; heading: string; chars: number }[]
}

/** 草稿审阅条目（草稿 + 归并预判） */
export interface IngestDraftItem {
  seq: number
  staged_at: string
  draft: DraftPoint
  /** endorse 背书既有点 / create 造新点 / covered 本源已背书 */
  action: 'endorse' | 'create' | 'covered'
  point_id: string
}

/** 归并计划（发布预览） */
export interface MergePlan {
  new_points: KnowledgePoint[]
  endorsements: { point_id: string; source_ref: KnowledgeSourceRef }[]
  already_covered: number
  actions: { action: string; point_id: string }[]
}

/** 发布回报 */
export interface ApplyReport {
  source_id: string
  lang: string
  new_points: number
  endorsed: number
  already_covered: number
  total_points: number
  /** 决策表规则：新增 / 替换 / 冲突跳过（0 = 未派生规则） */
  rules_new: number
  rules_replaced: number
  rules_conflicts: number
}

/** 一键导入开始回报 */
export interface IngestStartResponse {
  source_id: string
  chunks_total: number
}
