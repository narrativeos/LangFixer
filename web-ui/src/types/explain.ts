// 前端类型（与 shared-model 对齐）：LLM 讲解流式协议
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

/** SSE 流式事件（/gec/explain/stream） */
export interface LlmExplainStreamHandlers {
  onMeta?: (meta: { model: string; template: string; template_version: string }) => void
  onToken?: (token: string) => void
  onDone?: (done: { explanation: string; exercises: string }) => void
}
