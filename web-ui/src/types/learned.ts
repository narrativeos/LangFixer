// 前端类型（与 shared-model 对齐）：学习知识（向量召回）/ L3 训练飞轮
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。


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
