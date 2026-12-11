/**
 * API 域：检测与归因管线——detect / progress / attribute / analyze
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { AnalyzeResult, AttributionResult, DetectProgress, DetectResponse, SessionMeta } from '../types'
import { http, inTauri, tauri } from './transport'

export const detectApi = {
  detect(
    lang: string,
    text: string,
    category?: string,
    level?: number,
    forceLlm?: boolean,
    opts?: { signal?: AbortSignal; progressId?: string; refresh?: boolean },
  ): Promise<DetectResponse> {
    if (inTauri)
      return tauri!
        .invoke('detect', {
          lang,
          text,
          category: category ?? null,
          level: level ?? null,
          forceLlm: forceLlm ?? false,
          refresh: opts?.refresh ?? false,
          progressId: opts?.progressId ?? null,
        })
        .then((r) => r as DetectResponse)
    const url = category ? `/gec/detect?category=${encodeURIComponent(category)}` : '/gec/detect'
    return http
      .post<DetectResponse>(
        url,
        {
          lang,
          text,
          level: level ?? 1,
          force_llm: forceLlm ?? false,
          ...(opts?.refresh ? { refresh: true } : {}),
        },
        {
          signal: opts?.signal,
          timeout: forceLlm || (level ?? 1) >= 2 ? 180_000 : 60_000,
          ...(opts?.progressId ? { headers: { 'X-Progress-Id': opts.progressId } } : {}),
        },
      )
      .then((r) => r.data)
  },

  /** GET /gec/detect/progress?id= —— 检测阶段事件快照（仅 Web；桌面端经 detect:stage 事件直达）。
   *  found=false 表示后端尚未登记（POST 刚发出）或条目已回收，继续轮询即可 */
  detectProgress(id: string): Promise<DetectProgress> {
    return http
      .get<DetectProgress>('/gec/detect/progress', { params: { id }, timeout: 5_000 })
      .then((r) => r.data)
  },

  /** GET /gec/rules?lang= — 列出指定语言的所有规则（桌面端：invoke list_rules） */
  attribute(body: {
    lang: string
    error_type: string
    confidence: number
    session_error_count: number
    session_meta?: SessionMeta | null
  }): Promise<AttributionResult> {
    return http.post<AttributionResult>('/gec/attribute', body).then((r) => r.data)
  },

  /** POST /gec/analyze — 检测 + 归因一站式（桌面端：invoke analyze）；level 为三级响应级别（1/2/3，缺省 1）；
   *  Web 端支持 signal 取消；level>=2 时超时放宽到 180s */
  analyze(
    lang: string,
    text: string,
    sessionId?: string,
    level?: number,
    opts?: { signal?: AbortSignal; progressId?: string },
  ): Promise<AnalyzeResult> {
    if (inTauri)
      return tauri!
        .invoke('analyze', {
          lang,
          text,
          sessionId: sessionId ?? null,
          level: level ?? null,
          forceLlm: false,
          progressId: opts?.progressId ?? null,
        })
        .then((r) => r as AnalyzeResult)
    return http
      .post<AnalyzeResult>(
        '/gec/analyze',
        {
          lang,
          text,
          session_id: sessionId ?? null,
          level: level ?? 1,
        },
        {
          signal: opts?.signal,
          timeout: (level ?? 1) >= 2 ? 180_000 : 60_000,
          ...(opts?.progressId ? { headers: { 'X-Progress-Id': opts.progressId } } : {}),
        },
      )
      .then((r) => r.data)
  },

  /** GET /gec/tables（桌面端：invoke list_tables） */
}
