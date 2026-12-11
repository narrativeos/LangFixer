// 前端类型（与 shared-model 对齐）：检测历史
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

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
