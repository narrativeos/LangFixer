/**
 * API 域：差错反馈——采纳 / 操作记录 / 反思 LLM / 反馈历史
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { ErrorItem, FeedbackHistory, FeedbackResponse, ReflectLlmResult } from '../types'
import { http, inTauri, tauri } from './transport'

export const feedbackApi = {
  errorFeedback(
    lang: string,
    error: ErrorItem,
    action: 'adopt' | 'reject',
    reason?: string,
    ctx?: { src_text: string; corrected_text: string },
    sessionId?: string,
  ): Promise<FeedbackResponse> {
    if (inTauri)
      return tauri!
        .invoke('error_feedback', {
          lang,
          error,
          action,
          reason: reason ?? null,
          ctx: ctx ?? null,
          sessionId: sessionId ?? null,
        })
        .then((r) => r as FeedbackResponse)
    return http
      .post<FeedbackResponse>('/gec/feedback', {
        lang,
        error,
        action,
        reason: reason ?? null,
        session_id: sessionId ?? null,
        ...(ctx ?? {}),
      })
      .then((r) => r.data)
  },

  /** POST /gec/feedback/action — 执行反思建议（停用规则 / 删示例 / 删知识 / L3 负样本）（桌面端：invoke feedback_action） */
  feedbackAction(
    action: string,
    payload: Record<string, unknown>,
  ): Promise<{ ok: boolean; message: string }> {
    if (inTauri)
      return tauri!
        .invoke('feedback_action', { action, payload })
        .then((r) => r as { ok: boolean; message: string })
    return http
      .post<{ ok: boolean; message: string }>('/gec/feedback/action', { action, payload })
      .then((r) => r.data)
  },

  /** POST /gec/feedback/reflect-llm — LLM 深度反思（{lang}_reflect 模板；与确定性反思分离）（桌面端：invoke reflect_llm） */
  reflectLlm(lang: string, error: ErrorItem, reason?: string): Promise<ReflectLlmResult> {
    if (inTauri)
      return tauri!
        .invoke('reflect_llm', { lang, error, reason: reason ?? null })
        .then((r) => r as ReflectLlmResult)
    return http
      .post<ReflectLlmResult>('/gec/feedback/reflect-llm', { lang, error, reason: reason ?? null })
      .then((r) => r.data)
  },

  /** GET /gec/feedback/history — 反馈历史（按规则/层聚合统计 + 最近明细）（桌面端：invoke feedback_history） */
  feedbackHistory(lang: string, limit = 50): Promise<FeedbackHistory> {
    if (inTauri)
      return tauri!.invoke('feedback_history', { lang, limit }).then((r) => r as FeedbackHistory)
    return http
      .get<FeedbackHistory>('/gec/feedback/history', { params: { lang, limit } })
      .then((r) => r.data)
  },

}
