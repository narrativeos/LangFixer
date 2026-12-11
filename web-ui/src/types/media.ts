// 前端类型（与 shared-model 对齐）：载体审校（字段与后端 serde 逐字对齐，改一边必须改另一边）
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

import type { ErrorItem, LayerReport } from './detect'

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
