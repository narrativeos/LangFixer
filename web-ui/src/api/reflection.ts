/**
 * API 域：反思中心——反思运行 / 报告 / 建议
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { ReflectRunRequest, ReflectRunResponse, ReflectionReportFull, ReflectionReportSummary, ReflectionSuggestionRow } from '../types'
import { http, inTauri, tauri } from './transport'

export const reflectionApi = {
  // ─────────────────────────── 反思中心（P1） ───────────────────────────

  /** POST /gec/reflect/run — 生成反思报告（反馈聚合 + 测评证据 → 报告 + 建议队列） */
  runReflect(body: ReflectRunRequest): Promise<ReflectRunResponse> {
    if (inTauri) return tauri!.invoke('run_reflect', { body }).then((r) => r as ReflectRunResponse)
    return http.post<ReflectRunResponse>('/gec/reflect/run', body).then((r) => r.data)
  },

  /** GET /gec/reflect/reports — 反思报告历史（桌面端：invoke list_reflect_reports） */
  listReflectReports(lang?: string, limit = 20): Promise<{ reports: ReflectionReportSummary[] }> {
    if (inTauri)
      return tauri!
        .invoke('list_reflect_reports', { lang, limit })
        .then((r) => r as { reports: ReflectionReportSummary[] })
    const q = new URLSearchParams()
    if (lang) q.set('lang', lang)
    q.set('limit', String(limit))
    return http
      .get<{ reports: ReflectionReportSummary[] }>(`/gec/reflect/reports?${q.toString()}`)
      .then((r) => r.data)
  },

  /** GET /gec/reflect/report/:id — 报告详情（桌面端：invoke get_reflect_report） */
  getReflectReport(id: number): Promise<ReflectionReportFull> {
    if (inTauri) return tauri!.invoke('get_reflect_report', { id }).then((r) => r as ReflectionReportFull)
    return http.get<ReflectionReportFull>(`/gec/reflect/report/${id}`).then((r) => r.data)
  },

  /** GET /gec/reflect/suggestions — 建议队列（桌面端：invoke list_reflect_suggestions） */
  listReflectSuggestions(
    status?: string,
    lang?: string,
    limit = 50,
  ): Promise<{ suggestions: ReflectionSuggestionRow[] }> {
    if (inTauri)
      return tauri!
        .invoke('list_reflect_suggestions', { status, lang, limit })
        .then((r) => r as { suggestions: ReflectionSuggestionRow[] })
    const q = new URLSearchParams()
    if (status) q.set('status', status)
    if (lang) q.set('lang', lang)
    q.set('limit', String(limit))
    return http
      .get<{ suggestions: ReflectionSuggestionRow[] }>(`/gec/reflect/suggestions?${q.toString()}`)
      .then((r) => r.data)
  },

  /** PUT /gec/reflect/suggestion/:id — 更新建议状态（P2 消费入口） */
  updateReflectSuggestion(id: number, status: string): Promise<{ id: number; status: string }> {
    if (inTauri)
      return tauri!
        .invoke('update_reflect_suggestion', { id, status })
        .then((r) => r as { id: number; status: string })
    return http
      .put<{ id: number; status: string }>(`/gec/reflect/suggestion/${id}`, { status })
      .then((r) => r.data)
  },

}
