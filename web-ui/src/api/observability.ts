/**
 * API 域：§7 可观测性——request_summary 账本只读面
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { ObservabilityAlerts, ObservabilityDayRow, ObservabilitySourcesResponse } from '../types'
import { http } from './transport'

export const observabilityApi = {
  // ── §7 可观测性：request_summary 账本只读面（纯 GET，无副作用） ──────────────

  /** GET /gec/observability/alerts — 24h 窗口两路告警（完整性 / 质量） */
  observabilityAlerts(): Promise<ObservabilityAlerts> {
    return http.get<ObservabilityAlerts>('/gec/observability/alerts').then((r) => r.data)
  },

  /** GET /gec/observability/summary?days=N — day × 规则指纹聚合看板数据 */
  observabilitySummary(days: number): Promise<ObservabilityDayRow[]> {
    return http
      .get<ObservabilityDayRow[]>(`/gec/observability/summary?days=${days}`)
      .then((r) => r.data)
  },

  /** GET /gec/observability/sources?lang= — 线上 source 归因（反馈日志按来源聚合；
   *  采纳归因挂来源/provider 身份，§5 步 6） */
  observabilitySources(lang: string): Promise<ObservabilitySourcesResponse> {
    return http
      .get<ObservabilitySourcesResponse>(
        `/gec/observability/sources?lang=${encodeURIComponent(lang)}`,
      )
      .then((r) => r.data)
  },

}
