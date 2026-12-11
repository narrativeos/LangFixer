// 前端类型（与 shared-model 对齐）：端点管理 / 生产外部审校渠道
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

import type { ErrorItem } from './detect'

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
