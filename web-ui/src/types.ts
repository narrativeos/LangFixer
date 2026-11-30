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

// ─── 检测历史 ───

export interface HistoryListItem {
  id: number
  session_id: string | null
  lang: string
  text_preview: string
  error_count: number
  /** 检测总耗时（毫秒；无计时记录时为 null） */
  total_ms?: number | null
  /** 产生该记录时的程序版本号（旧记录无版本时为 null） */
  version?: string | null
  /** 检测时的参数快照（JSON 序列化的 DetectParams；旧记录为 null = 不可复用） */
  params_json?: string | null
  created_at: string
}

/** GET /gec/history 分页响应（桌面端 invoke list_history 同构） */
export interface HistoryListPage {
  items: HistoryListItem[]
  /** 同过滤口径（lang / session / q）的总条数 */
  total: number
  offset: number
  limit: number
}

export interface HistoryDetail {
  id: number
  session_id: string | null
  lang: string
  text: string
  errors_json: string
  analyzed_json: string | null
  /** JSON 序列化的各阶段计时（DetectTimings；无计时记录时为 null） */
  timings_json?: string | null
  /** JSON 序列化的层级贡献摘要（LayerReport[]；旧记录为 null） */
  layers_json?: string | null
  /** JSON 序列化的块矩阵句表（{spans, origins}；旧记录为 null = 无块数据） */
  units_json?: string | null
  /** 产生该记录时的程序版本号（旧记录无版本时为 null） */
  version?: string | null
  /** 检测时的参数快照（JSON 序列化的 DetectParams；旧记录为 null） */
  params_json?: string | null
  created_at: string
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

/** SSE 流式事件（/gec/explain/stream） */
export interface LlmExplainStreamHandlers {
  onMeta?: (meta: { model: string; template: string; template_version: string }) => void
  onToken?: (token: string) => void
  onDone?: (done: { explanation: string; exercises: string }) => void
}

/** 语言 / 引擎元信息（GET /gec/languages；桌面端：invoke('languages')）
 *  前端语言切换器据此展示真实引擎信息，避免与后端实际能力不一致 */
export interface LanguageInfo {
  lang: string
  name: string
  /** NLP 主路径服务（如「HanLP 英文（分词 + POS）」） */
  nlp_service: string
  /** 引擎类型（rule / statistical / llm） */
  engine: string
}

// ─── 运行时设置（GET/PUT /gec/settings） ───

/** LLM 参数（GET /gec/settings → llm） */
export interface LlmSettingsView {
  base_url: string
  api_key: string
  model: string
  timeout_secs: number
  /** 提示词模板目录（等价环境变量 LLM_PROMPTS_DIR） */
  prompts_dir: string
  /** 思考模式开关（false = 缺省，检测链路请求显式关闭服务端思考） */
  thinking: boolean
  /** true = LLM 已配置（api_key 非空） */
  enabled: boolean
}

/** LLM 请求模式（固定默认：前端用流式，外部 API 用非流式） */
export interface LlmModes {
  frontend: string
  external_api: string
}

/** 纠错模型预设视图（GET /gec/settings `models`；设置界面「纠错模型」选择器列表） */
export interface ModelView {
  /** 预设 id（`prompts/models.json`；如 `generic` / `cec4` / `cec3`） */
  id: string
  /** 展示名 */
  name: string
  /** 输出格式（`json` / `plain`） */
  output_format: string
  /** 是否启用（选择器仅列 enabled 条目） */
  enabled: boolean
}

/** 决策模型（vegaml）层参数（GET /gec/settings → decision） */
export interface DecisionSettings {
  /** 决策模型服务地址（如 http://127.0.0.1:4804） */
  endpoint: string
  /** vegaml 模型名 */
  model: string
  /** 请求超时（秒） */
  timeout_secs: number
  /** 弃权阈值：has_error_prob 低于该值视为无错误 */
  abstain_threshold: number
  /** true = 决策层已启用（zh v2 双头门控达标后默认开启，EVOLUTION #11.19 补五；
   *  设置界面「决策模型」卡片可开关） */
  enabled: boolean
  /** 配置生效来源（审计 F7）：settings_file（设置文件）> env（环境变量 GEC_DEC_*）
   *  > default（内置默认） */
  config_source?: 'settings_file' | 'env' | 'default'
}

/** L3 特征模型层参数（GET /gec/settings → l3；三期：level 3 先跑特征模型，LLM 收缩到纯长尾） */
export interface L3Settings {
  /** 特征模型服务地址（如 http://127.0.0.1:4806） */
  endpoint: string
  /** 模型名（微调后为 checkpoint 名） */
  model: string
  /** 请求超时（秒） */
  timeout_secs: number
  /** 弃权阈值：概率灰区上界；灰区 / 服务不可用时 LLM 长尾兜底 */
  abstain_threshold: number
  /** true = 特征模型层已启用（默认开启；GEC_L3_ENABLED=0/false 或设置界面可关闭） */
  enabled: boolean
}

/** L3 飞轮状态（GET /gec/l3/status；三期闭环：确认样本汇入 → 积累提醒 → 重训练） */
export interface L3FlywheelStatus {
  /** 该语言样本总数（正 + 负） */
  samples: number
  /** 采纳平行语料句对数（adopted.jsonl；旧服务端无此字段） */
  adopted?: number
  /** 负偏好条数（rejected.jsonl；旧服务端无此字段） */
  rejected?: number
  /** 上次重训练时间（ISO 8601；从未训练过为 null） */
  last_retrain_at: string | null
  /** 是否建议重训练（样本积累够 + 冷却期已过） */
  retrain_ready: boolean
  /** feature-model 服务是否可达 */
  service_available: boolean
  /** 当前模型名（服务不可达时 null） */
  model: string | null
  /** 当前模型 dev F1（服务不可达 / 无 dev 集时 null） */
  f1: number | null
}

/** L3 飞轮重训练结果（POST /gec/l3/retrain） */
export interface L3RetrainResult {
  /** 模型是否已热切换（false = F1 显著退化，保留旧模型） */
  swapped: boolean
  /** 未切换时的原因 */
  reason?: string
  /** 重训练前 dev F1 */
  before_f1?: number | null
  /** 重训练后 dev F1 */
  after_f1?: number | null
  /** 样本统计 {confirmed, base, total} */
  samples?: { confirmed: number; base: number; total: number }
  /** 本次重训练时间（ISO 8601） */
  retrain_at: string
}

/** GET /gec/settings 响应 */
export interface AppSettings {
  hanlp_endpoint: string
  llm: LlmSettingsView
  llm_modes: LlmModes
  /** 当前选中的纠错模型预设 id（`prompts/models.json` 注册表；缺省 `generic`） */
  llm_model_id: string
  /** ③ 自动双判开关（影子臂并行判 + 判定落库） */
  llm_dual_judge: boolean
  /** 双判影子臂预设 id（旧配置兼容：显式端点字段为空时按此预设解析） */
  llm_dual_model_id: string
  /** 双判影子臂端点 Base URL（展示生效值；空 = 预设解析不出端点，双判跳过） */
  llm_dual_base_url?: string
  /** 双判影子臂模型名（同上） */
  llm_dual_model?: string
  /** 双判影子臂 API Key（空 = 运行时复用主判密钥） */
  llm_dual_api_key?: string
  /** 可用纠错模型预设列表（「纠错模型」选择器；仅含 enabled 条目） */
  models: ModelView[]
  /** 离线模式（等价环境变量 GEC_OFFLINE=1）：检测器仅用本地规则，跳过远端 NLP 服务 */
  offline_mode: boolean
  /** 决策表目录（等价环境变量 GEC_TABLES_DIR） */
  tables_dir: string
  /** 规则词表目录（等价环境变量 GEC_LEXICONS_DIR；zh/en/ja 共用） */
  lexicons_dir: string
  /** 决策模型（vegaml）层参数 */
  decision: DecisionSettings
  /** L3 特征模型层参数（三期：level 3 先跑特征模型，LLM 收缩到纯长尾） */
  l3?: L3Settings
  /** 嵌入引擎配置（向量召回用；未配置时召回静默禁用） */
  embedding: EmbeddingConfig
  /** 载体（图片 / PDF / Word）审校设置（两端同一份定义：`media-flow`） */
  media?: MediaSettingsView
  /** 生产库每日备份：enabled = 设置愿望 ∧ launchd 实存态，installed = 实存态（仅 macOS 可装） */
  db_backup?: DbBackupView
  /** 知识层运行状态：短路门开关 + zh/en/ja 积累条数（旧服务端可能缺失，用前先判空） */
  knowledge_status?: KnowledgeStatusView
}

/** 知识层运行状态（GET /gec/settings.knowledge_status） */
export interface KnowledgeStatusView {
  /** ②.5 知识短路门是否开启（GEC_KNOWLEDGE_LLM_GATE=1） */
  llm_gate: boolean
  zh: number
  en: number
  ja: number
}

// ─── 进化中心 · 端点管理（api-server routes/providers.rs；画布 N01–N04） ───────

/** 身份视图（N01 分组枚举 + N02 表单数据源；type_map 可调故直出） */
export interface ProviderIdentityView {
  id: string
  name: string
  /** 身份类别：决定请求形态模板与兼容层缺省 */
  kind: 'midu' | 'fangzheng' | 'custom_rest'
  /** provider 原始类型码 → LangFixer error_type 映射表（草稿；N03 实调后可调） */
  type_map: Record<string, string>
  default_base_url: string
  timeout_secs: number
}

/** 兼容层：响应 JSON 的字段映射（gec-providers/src/compat.rs） */
export interface CompatLayer {
  /** 问题数组在响应 JSON 中的点路径（如 data.results；空 = 顶层即数组） */
  issues_path: string
  /** 原文片段字段 */
  src_field: string
  /** 建议替换字段 */
  ref_field: string
  /** 类型码字段 */
  type_field: string
  /** span 数组字段 [start, end]（与 start_field/len_field 二选一） */
  span_field?: string | null
  /** 起点字段（配 len_field） */
  start_field?: string | null
  /** 长度字段 */
  len_field?: string | null
  /** span 单位 */
  span_unit: 'bytes' | 'chars' | 'sentence_diff'
  /** 原句字段（SentenceDiff 定位） */
  original_field?: string | null
  /** 纠正句字段（SentenceDiff 定位） */
  corrected_field?: string | null
}

/** 校对项范围项（gec-providers ScopeItem） */
export type ScopeItem = 'spelling' | 'punctuation' | 'grammar' | 'style' | 'semantic'

/** 端点视图（密钥永不下发；has_key 供 UI 显示「已配置」） */
export interface ProviderEndpointView {
  id: string
  identity: string
  base_url: string
  has_key: boolean
  /** 应用 id（蜜度等 OAuth2 厂商用；非密，服务端直出） */
  app_id: string
  compat: CompatLayer | null
  request_text_field: string
  request_scope_field: string
  scope: { items: ScopeItem[] }
  timeout_secs: number
  breaker: { threshold: number; cooldown_secs: number }
  enabled: boolean
  /** E6 门禁：最近一次探测成功且 can_go_live 才为真 */
  gate_passed: boolean
  /** 熔断器实时态 */
  breaker_state: 'closed' | 'open' | 'half-open'
  /** 评测臂名 */
  arm_name: string
  /** 配置指纹（12 位 hex；配置变更即变，provider 臂缓存键与污染判定用） */
  fingerprint: string
}

/** GET /gec/providers 响应 */
export interface ProvidersView {
  identities: ProviderIdentityView[]
  endpoints: ProviderEndpointView[]
}

/** POST /gec/providers/endpoints 请求体（= N02 整表单；api_key 省略 = 保留旧值） */
export interface ProviderUpsertRequest {
  /** 实例短名；省略 = 新建自动起名 */
  id?: string
  identity: string
  base_url: string
  api_key?: string
  /** 应用 id（蜜度需 appId + appSecret；省略 = 保留旧值） */
  app_id?: string
  compat?: CompatLayer
  request_text_field?: string
  request_scope_field?: string
  scope?: { items: ScopeItem[] }
  timeout_secs?: number
  breaker?: { threshold: number; cooldown_secs: number }
}

/** POST /gec/providers/probe 响应（= ProbeReport 平铺字段 + 门禁持久化结果） */
export interface ProbeResponse {
  /** 调用是否成功（鉴权 + 解析通过） */
  ok: boolean
  /** 端到端延迟（毫秒；失败为 0） */
  latency_ms: number
  /** 样例句命中的归一问题 */
  issues: {
    span: [number, number]
    src: string
    ref: string
    type_code: string
    error_type?: string
  }[]
  /** 类型映射率预览 */
  types: { total: number; exact: number; canonical: number; unmapped: string[] }
  /** E6 上线门结论 */
  can_go_live: boolean
  /** 结论理由（N03 文案直出） */
  reasons: string[]
  /** 失败原因（ok=false 时） */
  error?: string
  /** 探测通过并已把 gate_passed 持久化到该端点 */
  gate_passed_persisted: boolean
  endpoint_id: string | null
}

/** 生产库每日备份视图（GET /gec/settings.db_backup） */
export interface DbBackupView {
  /** 设置愿望原值：开关真实位置 */
  setting: boolean
  /** 真实可用态：设置开着且 launchd 任务实存 */
  enabled: boolean
  /** launchd 实存态（plist 在且已加载） */
  installed: boolean
  /** 备份目录（任务烘焙的绝对路径） */
  dest: string
}

/** 载体审校设置（`media_flow::settings::MediaSettings` 的设置面子集） */
export interface MediaSettingsView {
  /** 总开关（默认关闭：未开启时载体面板给出「为什么不能开工」） */
  enabled: boolean
  /** 默认工作模式：simple（零 CLI，只出清单/正误表）/ advanced（三家适配器，可回写） */
  mode: string
  /** 默认回写模式：overlay（决策 ①）/ comment / in_place / list_only */
  apply_mode: string
  /** job 工作目录根（空 = 相对当前目录的 media-jobs/；改目录需重启） */
  workdir: string
  /** A 档：读结构层（文字层 / 文本层 / docx run）——真值，默认开 */
  use_structure_layer: boolean
  /** B 档：多模态 LLM 视觉抽取（默认关） */
  use_vision: boolean
  /** C 档：本地 OCR（默认关；PdfCraft 内置 OCR 仅英文） */
  use_ocr: boolean
  /** 视觉档模型（空 = 复用 `llm.model`） */
  vision_model: string
  /** 检测响应级别（语义同 `/gec/detect` 的 level；默认 3 = 火力全开） */
  level: number
  /** 强制走 LLM 层（默认 true，与 level 3 同调） */
  force_llm: boolean
  /** 视觉 / OCR 抽取的最低置信度（低于此值只进列表不画框） */
  min_confidence: number
}

/** PUT /gec/settings 请求体（部分更新：仅提供要修改的字段） */
export interface UpdateSettingsBody {
  hanlp_endpoint?: string
  /** 当前选中的纠错模型预设 id（`prompts/models.json` 注册表；缺省 `generic`） */
  llm_model_id?: string
  /** ③ 自动双判开关 */
  llm_dual_judge?: boolean
  /** 双判影子臂预设 id（旧配置兼容） */
  llm_dual_model_id?: string
  /** 双判影子臂独立端点 Base URL（与影子模型成对；两者留空 = 沿用预设） */
  llm_dual_base_url?: string
  /** 双判影子臂独立模型名 */
  llm_dual_model?: string
  /** 双判影子臂独立 API Key（留空 = 复用主判密钥） */
  llm_dual_api_key?: string
  llm?: {
    base_url?: string
    api_key?: string
    model?: string
    timeout_secs?: number
    prompts_dir?: string
    /** 思考模式开关（后端已接受，见 settings.rs LlmSettings.thinking） */
    thinking?: boolean
  }
  offline_mode?: boolean
  /** 生产库每日备份开关：true 注册 launchd 任务，false 撤销；失败报错不落盘 */
  db_backup_enabled?: boolean
  tables_dir?: string
  lexicons_dir?: string
  decision?: {
    endpoint?: string
    model?: string
    timeout_secs?: number
    abstain_threshold?: number
    enabled?: boolean
  }
  l3?: {
    endpoint?: string
    model?: string
    timeout_secs?: number
    abstain_threshold?: number
    enabled?: boolean
  }
  embedding?: {
    endpoint?: string
    api_key?: string
    model?: string
    timeout_secs?: number
  }
  /** 载体（图片 / PDF / Word）审校设置（部分更新；两端同构） */
  media?: {
    enabled?: boolean
    mode?: string
    apply_mode?: string
    workdir?: string
    use_structure_layer?: boolean
    use_vision?: boolean
    use_ocr?: boolean
    vision_model?: string
    level?: number
    force_llm?: boolean
    min_confidence?: number
  }
}

/** 设置测试目标 */
export type SettingsTestTarget =
  | 'hanlp'
  | 'llm'
  | 'llm_dual'
  | 'decision'
  | 'l3'
  | 'embedding'
  | 'tables_dir'
  | 'lexicons_dir'
  | 'all'

/** POST /gec/settings/test 响应（桌面端 invoke('test_setting') 同构） */
export interface SettingsTestResult {
  target: string
  ok: boolean
  /** 结果说明（通过时为能力摘要，失败时为具体原因） */
  message: string
  /** 耗时（毫秒） */
  latency_ms: number
  /** 未探测的跳过（该层未启用）：不与「通过」混谈 */
  skipped?: boolean
  /** target = "all" 时：全部项目的逐项结果 */
  results?: SettingsTestResult[]
}

/** 依赖服务单项状态（GET /gec/deps；监督器探测 + 主动拉起结果） */
export interface DepStatus {
  id: string
  label: string
  endpoint: string
  /** pending 未探测 | ok 就绪 | starting 拉起中 | failed 不可用 | skipped 可选服务资源不足跳过 | off 设置关闭/未配置 */
  state: 'pending' | 'ok' | 'starting' | 'failed' | 'skipped' | 'off'
  /** 本机可拉起（loopback 地址 + 服务目录与 venv 存在） */
  managed: boolean
  /** 由监督器拉起（区别于外部已在跑） */
  auto: boolean
  reason?: string | null
  /** 拉不起来时的补救指引（是否有其他机器/资源可部署） */
  hint?: string | null
  latency_ms: number
}

export interface DepsSnapshot {
  updated_at: string
  items: DepStatus[]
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

/** 嵌入引擎配置（向量召回用；未配置 endpoint 时召回静默禁用） */
export interface EmbeddingConfig {
  endpoint: string
  api_key: string
  model: string
  timeout_secs: number
}

/** 学习知识条目（向量召回用；LLM 反馈 + 手动录入） */
export interface LearnedKnowledge {
  id: number
  lang: string
  text: string
  error_type: string
  correction: string
  source: string
  created_at: string
}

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

/** 知识召回测试结果（「沉淀为知识」流程：测试 ②.5 是否命中） */
export interface RecallTestResult {
  /** 余弦相似度（null = 无法测试） */
  similarity: number | null
  /** 召回阈值（与 ②.5 知识召回层一致） */
  threshold: number
  /** 是否预期命中（null = 无法测试：未配置嵌入服务 / 嵌入调用失败） */
  would_hit: boolean | null
  note: string
}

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

// ── 载体（图片）审校：MULTIMODAL.md §7 面板 / §8 设置 ──────────────────────
// 字段名与后端 serde 逐字对齐（`api-server/src/media_jobs.rs` + `media-core/src/model.rs`），
// 改一边必须改另一边——`lib/media.test.ts` 用真实 annotations.json 的形状做断言。

/** job 阶段（`MediaStage`，snake_case） */
export type MediaStage =
  | 'queued'
  | 'copying'
  | 'inspecting'
  | 'extracting'
  | 'detecting'
  | 'remapping'
  | 'ready'
  | 'applying'
  | 'applied'
  | 'failed'

/** 载体大类（`CarrierKind`） */
export type MediaCarrierKind = 'image' | 'pdf' | 'docx' | 'other'

/** 回写模式（`ApplyMode`；默认 overlay = 不改原文） */
export type MediaApplyMode = 'overlay' | 'comment' | 'in_place' | 'list_only'

/**
 * 工作模式（`JobMode`，§15.1）：决定「谁来读这份载体」。
 * `simple` = 零外部 CLI（文档纯 Rust 解析、图片走视觉模型），只出清单与正误表，不回写载体；
 * `advanced` = 交给三家适配器（photocraft / pdfcraft / wordcraft），可回写载体。
 */
export type MediaMode = 'simple' | 'advanced'

/** 预览面种类（`PreviewKind`）：前端据此选渲染分支——画布能画框，文档视图只高亮不画框 */
export type MediaPreviewKind = 'none' | 'image_canvas' | 'doc_text'

/** 某载体的模式可用性（后端 `mode_gate` 的口径：灰掉的原因必须带退路） */
export interface MediaModeAvailability {
  available: boolean
  reason?: string | null
}

/** 模式卡：`probes.modes[carrier]` 与 `inspect.modes` 同一结构 */
export interface MediaModeCards {
  simple: MediaModeAvailability
  advanced: MediaModeAvailability
}

/** 文本来源档（`ExtractSource`） */
export type MediaExtractSource = 'structure' | 'vision' | 'ocr'

/**
 * 落点（`media_core::Region`）：**内部标签** `region`，snake_case。
 * `unlocated` 绝不能画框（§7 交互约束），只进「未能定位」列表。
 */
export type MediaRegion =
  | { region: 'image_box'; x: number; y: number; w: number; h: number }
  | {
      region: 'layer_ref'
      layer_id: number
      kind: string
      bounds?: [number, number, number, number]
    }
  | { region: 'page_box'; page: number; x: number; y: number; w: number; h: number }
  | { region: 'run_ref'; part: string; run_range: [number, number] }
  | { region: 'unlocated' }

/** 标注样式（`MarkStyle`） */
export interface MediaMarkStyle {
  kind: string
  color: string
}

/** 一条回映射后的标注（`Annotation`）：`error` 与文本检测同构 → 归因 / 讲解 / 反馈全接得上 */
export interface MediaAnnotation {
  id: number
  error: ErrorItem
  unit_id: number
  /** 标注在所属单元内的字节区间 */
  local_span: [number, number]
  region: MediaRegion
  apply: MediaApplyMode
  style: MediaMarkStyle
  /** 定位告警：UI 必须显示，不允许把定位失败伪装成定位成功 */
  locate_warning?: string
}

/** 抽取到的文本单元（`TextUnit`） */
export interface MediaTextUnit {
  id: number
  text: string
  source: MediaExtractSource
  region: MediaRegion
  /** 抽取置信度（structure 恒 1.0；vision 由模型给出） */
  confidence: number
  /** 能否无损回写（扁平位图 = false → UI 不该出现「改原文」） */
  editable: boolean
  page: number | null
}

/** 拼接产物（`Stitched`）：检测输入 + offset 反查表 */
export interface MediaStitched {
  text: string
  unit_ranges: [number, [number, number]][]
  separator: string
}

/** 载体探测结果（`CarrierInfo`） */
export interface MediaCarrierInfo {
  kind: MediaCarrierKind
  width: number | null
  height: number | null
  pages: number | null
  /** 探测到的文本单元数（0 = 无文字层 → 只能走视觉档） */
  text_units: number
  editable: boolean
  warnings: string[]
}

/** 产物路径（`Artifacts`） */
export interface MediaArtifacts {
  source: string
  editable: string | null
  preview: string | null
  annotations_json: string
}

/** 一个载体审校 job（`MediaJob`） */
export interface MediaJob {
  id: string
  filename: string
  kind: MediaCarrierKind
  /** 工作模式：simple = 零 CLI；advanced = 三家适配器 */
  mode: MediaMode
  /** 预览面：image_canvas 才能画框；doc_text 只做段落高亮（§15.3） */
  preview_kind: MediaPreviewKind
  /** 实际干活的工具（document-parse / photocraft / pdfcraft / wordcraft / vision） */
  tool?: string
  stage: MediaStage
  error?: string
  carrier?: MediaCarrierInfo
  units: MediaTextUnit[]
  extraction: string
  extraction_model?: string
  stitched?: MediaStitched
  annotations: MediaAnnotation[]
  layers: LayerReport[]
  apply_mode: MediaApplyMode
  artifacts: MediaArtifacts
  warnings: string[]
  created_at: string
  updated_at: string
}

/** POST /gec/media/probes 响应（各家工具 + 视觉档就绪情况） */
export interface MediaProbes {
  /** 多模态总开关（`media.enabled`）：false = 探测可用但建 job 会 503 */
  enabled?: boolean
  /** 各载体的模式卡（§15.1）：前端灰不灰、后端放不放行必须同一口径 */
  modes?: Partial<Record<'image' | 'pdf' | 'docx', MediaModeCards>>
  /** 设置里的默认档（`media.mode`） */
  mode_default?: MediaMode
  photocraft?: { app: string; ready: boolean; version?: string; bin?: string; degraded_reason?: string }
  pdfcraft?: { app: string; ready: boolean; version?: string; bin?: string; degraded_reason?: string }
  wordcraft?: { app: string; ready: boolean; version?: string; bin?: string; degraded_reason?: string }
  vision?: {
    app: string
    enabled: boolean
    ready: boolean
    model?: string
    template?: string
    min_confidence?: number
    /** 上传前压缩口径（`GEC_MEDIA_VISION_MAX_EDGE` / `_MAX_BYTES` / `_JPEG_QUALITY`） */
    max_edge?: number
    max_bytes?: number
    jpeg_quality?: number
    degraded_reason?: string
  }
  ocr?: { app: string; enabled: boolean; ready: boolean; degraded_reason?: string }
}

/** POST /gec/media/inspect 响应 */
export interface MediaInspectResult {
  kind: MediaCarrierKind
  /** 模式卡：哪一档能开工、不能的话原因与退路（与后端 gate 同一口径） */
  modes?: MediaModeCards
  /** 简单模式探到的结构（零 CLI，不猜坐标） */
  simple?: MediaCarrierInfo
  carrier: MediaCarrierInfo
  probe?: { app: string; ready: boolean; version?: string; bin?: string; degraded_reason?: string }
}

/** 导出正误表的人工改写（`RowOverride`） */
export interface MediaRowOverride {
  annotation_id: number
  job_id?: string
  original?: string
  suggestion?: string
  category?: string
  /** `"计"` / `"计1"` / `"不计"`（宽松解析） */
  counted?: string
  note?: string
  checked?: boolean
}

/** POST /gec/media/report 请求体 */
export interface MediaReportBody {
  job_ids?: string[]
  accepted_ids?: number[]
  rejected_ids?: number[]
  overrides?: MediaRowOverride[]
  docx?: boolean
  title?: string
}

/** POST /gec/media/report 响应 */
export interface MediaReportResult {
  report_id: string
  dir: string
  candidates: number
  exported: number
  dropped_ids: number[]
  meta: {
    title: string
    lang: string
    generated_at: string
    carriers: string[]
    extractions: string[]
    models: string[]
    note: string
  }
  rows: Record<string, unknown>[]
  paths: { json: string; markdown: string; html: string; docx?: string | null }
  warnings: string[]
}

// ── 文档级审校作业（10 万字+，doc-detect-flow）────────────────────

/** 作业块级进度（`DocJobProgress`） */
export interface DocJobProgress {
  total: number
  done: number
  cached: number
  skipped: number
  failed: number
  parse_failed: number
  pending: number
}

/** 作业列表行 */
export interface DocJobListItem {
  id: string
  lang: string
  status: 'created' | 'running' | 'done' | 'cancelled'
  created_at: string
  progress: DocJobProgress
  coverage: number
}

/** GET /gec/doc-jobs/:id 详情 */
export interface DocJobDetail extends DocJobListItem {
  text_chars: number
  chunk_target: number
  cancelling: boolean
}

/** 单块状态行（结果端点） */
export interface DocChunkRow {
  index: number
  owner: [number, number]
  status: 'pending' | 'done' | 'cached' | 'skipped' | 'failed' | 'parse_failed'
  error: string | null
  risk: number
}

/** GET /gec/doc-jobs/:id/results */
export interface DocJobResults {
  errors: ErrorItem[]
  progress: DocJobProgress
  coverage: number
  complete: boolean
  chunks: DocChunkRow[]
}

/** POST /gec/doc-jobs 响应 */
export interface DocJobCreated {
  job_id: string
  chunks: number
  status: string
}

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

// ─── 生产外部审校渠道（第五批，画布 provider-workflow） ───

/** GET/PUT /gec/providers/channel 设置段（routes/provider_channel.rs） */
export interface ProviderChannelSettings {
  enabled: boolean
  /** 渠道形态：全文平级 / 灰区分流位 / 两者并存 */
  form: 'parallel' | 'fallback' | 'both'
  /** 勾选的端点实例 id（未上线实例会被服务端点名跳过） */
  endpoints: string[]
  /** 融合策略（C02） */
  strategy: 'suggest' | 'consensus' | 'gray_fill'
  /** 兜底位分流（C03） */
  fallback_mode: 'llm_backfill' | 'dual' | 'provider_first'
  llm_sample_pct: number
  per_doc_limit: number
  daily_budget: number
  cache: boolean
}

export interface ChannelGapRow {
  /** 全文字节 span */
  span: [number, number]
  reason: string
}

export interface ChannelEndpointUsed {
  identity: string
  endpoint_id: string
  fingerprint: string
  arm_name: string
}

/** POST /gec/providers/channel 响应：merged 已含共识；gaps 是「继续+标注」的缺口句 */
export interface ChannelRunResponse {
  merged: ErrorItem[]
  provider_only: number
  consensus: number
  gaps: ChannelGapRow[]
  truncated: number
  breaker_open: boolean
  sent: number
  endpoints: ChannelEndpointUsed[]
  latency_ms: number
  fallback_mode: string
  notes: string[]
}

