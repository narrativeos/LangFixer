/**
 * API 域：决策表——读 / 写 / 校验 / 试跑 / 版本 / 回滚
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { AttributionResult, DecisionTableMeta, DecisionTableView, TableVersion, ValidateResponse } from '../types'
import { http, inTauri, tauri } from './transport'

export const tablesApi = {
  listTables(): Promise<DecisionTableMeta[]> {
    if (inTauri) return tauri!.invoke('list_tables').then((r) => r as DecisionTableMeta[])
    return http.get<DecisionTableMeta[]>('/gec/tables').then((r) => r.data)
  },

  /** GET /gec/tables/:lang（桌面端：invoke get_table，仅返回原始 JDM JSON） */
  getTable(lang: string): Promise<DecisionTableView> {
    if (inTauri)
      return tauri!.invoke('get_table', { lang }).then((r) => ({
        meta: { lang, version: '', updated_at: '' },
        raw: r as string,
      }))
    return http.get<DecisionTableView>(`/gec/tables/${lang}`).then((r) => r.data)
  },

  /** PUT /gec/tables/:lang — 热更新（原始 JDM JSON 字符串；桌面端：invoke update_table） */
  putTable(lang: string, raw: string): Promise<DecisionTableMeta> {
    if (inTauri) return tauri!.invoke('update_table', { lang, tableJson: raw }).then((r) => r as DecisionTableMeta)
    return http
      .put<DecisionTableMeta>(`/gec/tables/${lang}`, raw, {
        headers: { 'Content-Type': 'application/json' },
        transformRequest: [(data: unknown) => data],
      })
      .then((r) => r.data)
  },

  /** POST /gec/tables/:lang/validate — dry-run 校验（不替换当前表，返回具体错误） */
  validateTable(lang: string, raw: string): Promise<ValidateResponse> {
    return http
      .post<ValidateResponse>(`/gec/tables/${lang}/validate`, raw, {
        headers: { 'Content-Type': 'application/json' },
        transformRequest: [(data: unknown) => data],
      })
      .then((r) => r.data)
  },

  /** POST /gec/tables/:lang/try — 用给定上下文对当前内存表试算（改行 → 试算 → 确认） */
  tryTable(
    lang: string,
    ctx: {
      error_type: string
      confidence?: number
      session_error_count?: number
      grammar_point?: string | null
    },
  ): Promise<AttributionResult> {
    return http
      .post<AttributionResult>(`/gec/tables/${lang}/try`, {
        lang,
        error_type: ctx.error_type,
        confidence: ctx.confidence ?? 0.9,
        session_error_count: ctx.session_error_count ?? 0,
        session_meta: null,
        grammar_point: ctx.grammar_point ?? null,
      })
      .then((r) => r.data)
  },

  /** GET /gec/tables/:lang/versions — 版本历史（新 → 旧） */
  listTableVersions(lang: string, limit = 50): Promise<TableVersion[]> {
    return http
      .get<TableVersion[]>(`/gec/tables/${lang}/versions`, { params: { limit } })
      .then((r) => r.data)
  },

  /** POST /gec/tables/:lang/rollback — 回滚到指定版本（重新走校验 + 原子替换） */
  rollbackTable(lang: string, version: number): Promise<DecisionTableMeta> {
    return http
      .post<DecisionTableMeta>(`/gec/tables/${lang}/rollback`, { version })
      .then((r) => r.data)
  },

  /** PUT /gec/rules/:lang/toggles — 批量设置规则开关（持久化，重启不丢；桌面端：invoke put_toggles） */
}
