/**
 * API 域：检测历史——列表 / 详情 / 删除 / 清空
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { DetectTimings, HistoryDetail, HistoryListItem, HistoryListPage } from '../types'
import { http, inTauri, tauri } from './transport'

/** 桌面端历史详情 → 列表项（与 Web 端 /gec/history 列表结构一致） */
function toHistoryListItem(h: HistoryDetail): HistoryListItem {
  let errorCount = 0
  try {
    errorCount = (JSON.parse(h.errors_json) as unknown[]).length
  } catch {
    /* 忽略无法解析的 errors_json */
  }
  let totalMs: number | null = null
  if (h.timings_json) {
    try {
      totalMs = (JSON.parse(h.timings_json) as DetectTimings).total_ms ?? null
    } catch {
      /* 忽略无法解析的 timings_json */
    }
  }
  return {
    id: h.id,
    session_id: h.session_id,
    lang: h.lang,
    text_preview: Array.from(h.text).slice(0, 80).join(''),
    error_count: errorCount,
    total_ms: totalMs,
    version: h.version ?? null,
    created_at: h.created_at,
  }
}

export const historyApi = {
  listHistory(params?: {
    session_id?: string
    lang?: string
    limit?: number
    offset?: number
    q?: string
  }): Promise<HistoryListPage> {
    if (inTauri)
      return tauri!
        .invoke('list_history', {
          sessionId: params?.session_id ?? null,
          lang: params?.lang ?? null,
          limit: params?.limit ?? null,
          offset: params?.offset ?? null,
          q: params?.q ?? null,
        })
        .then((r) => {
          const p = r as { items: HistoryDetail[]; total: number; offset: number; limit: number }
          return {
            items: p.items.map(toHistoryListItem),
            total: p.total,
            offset: p.offset,
            limit: p.limit,
          }
        })
    return http.get<HistoryListPage>('/gec/history', { params }).then((r) => r.data)
  },

  /** GET /gec/history/:id — 查看单条详情（桌面端：invoke get_history） */
  getHistory(id: number): Promise<HistoryDetail> {
    if (inTauri) return tauri!.invoke('get_history', { id }).then((r) => r as HistoryDetail)
    return http.get<HistoryDetail>(`/gec/history/${id}`).then((r) => r.data)
  },

  /** DELETE /gec/history/:id — 删除单条（桌面端：invoke remove_history） */
  removeHistory(id: number): Promise<void> {
    if (inTauri) return tauri!.invoke('remove_history', { id }).then(() => undefined)
    return http.delete(`/gec/history/${id}`).then(() => undefined)
  },

  /** DELETE /gec/history — 清空全部（桌面端：invoke clear_history） */
  clearHistory(): Promise<{ deleted: number }> {
    if (inTauri) return tauri!.invoke('clear_history').then((n) => ({ deleted: n as number }))
    return http.delete<{ deleted: number }>('/gec/history').then((r) => r.data)
  },

  /** POST /gec/attribute */
}
