/**
 * API 域：学习会话——会话档案 / 错题本 / 复习队列 / 全局统计
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { LearningStats, Mistake, ReviewRating, SessionAnalysis, SessionMeta, SessionRecord } from '../types'
import { http, inTauri, tauri } from './transport'

export const sessionApi = {
  createSession(body: { lang: string; upstream_id?: string }): Promise<SessionMeta> {
    return http.post<SessionMeta>('/gec/sessions', body).then((r) => r.data)
  },

  /** GET /gec/sessions/:id — 获取会话详情（桌面端：invoke('get_session')，不存在时按 lang 建档） */
  getSession(id: string, lang = 'zh'): Promise<SessionRecord> {
    if (inTauri)
      return tauri!.invoke('get_session', { sessionId: id, lang }).then((r) => r as SessionRecord)
    return http.get<SessionRecord>(`/gec/sessions/${id}`).then((r) => r.data)
  },

  /** PUT /gec/sessions/:id/profile — 更新学习者画像（母语 / 自评 CEFR；部分更新）
   *  桌面端：invoke('update_session_profile')（同构） */
  updateSessionProfile(
    id: string,
    body: { lang?: string; native_language?: string; cefr?: string },
  ): Promise<SessionRecord> {
    const lang = body.lang ?? 'zh'
    if (inTauri)
      return tauri!
        .invoke('update_session_profile', {
          sessionId: id,
          lang,
          nativeLanguage: body.native_language ?? null,
          cefr: body.cefr ?? null,
        })
        .then((r) => r as SessionRecord)
    return http.put<SessionRecord>(`/gec/sessions/${id}/profile`, body).then((r) => r.data)
  },

  /** GET /gec/sessions/:id/mistakes — 错题本列表（Phase 2 学习扩展）
   *  桌面端：invoke('session_mistakes')（同构） */
  listSessionMistakes(id: string): Promise<Mistake[]> {
    if (inTauri)
      return tauri!.invoke('session_mistakes', { sessionId: id }).then((r) => r as Mistake[])
    return http.get<Mistake[]>(`/gec/sessions/${id}/mistakes`).then((r) => r.data)
  },

  /** GET /gec/sessions/:id/review — 到期复习队列（Phase 2 间隔复习）
   *  桌面端：invoke('session_review_queue')（同构） */
  listReviewQueue(id: string): Promise<Mistake[]> {
    if (inTauri)
      return tauri!.invoke('session_review_queue', { sessionId: id }).then((r) => r as Mistake[])
    return http.get<Mistake[]>(`/gec/sessions/${id}/review`).then((r) => r.data)
  },

  /** POST /gec/sessions/:id/mistakes/:mid/review — 记录一次复习结果
   *  （FSRS 四键：again/hard/good/easy → 间隔按记忆状态与评分个性化递增，到期 ≥30 天已掌握）
   *  桌面端：invoke('review_mistake')（同构） */
  reviewMistake(id: string, mistakeId: number, rating: ReviewRating): Promise<{ ok: boolean }> {
    if (inTauri)
      return tauri!
        .invoke('review_mistake', { sessionId: id, mistakeId, rating })
        .then(() => ({ ok: true }))
    return http
      .post<{ ok: boolean }>(`/gec/sessions/${id}/mistakes/${mistakeId}/review`, { rating })
      .then((r) => r.data)
  },

  /** POST /gec/sessions/:id/mistakes/:mid/review/undo — 撤销最近一次复习
   *  （还原复习前记忆状态；每卡仅一次，5s 时间窗由 UI 侧把关）
   *  桌面端：invoke('undo_review_mistake')（同构） */
  undoReviewMistake(id: string, mistakeId: number): Promise<{ ok: boolean }> {
    if (inTauri)
      return tauri!
        .invoke('undo_review_mistake', { sessionId: id, mistakeId })
        .then(() => ({ ok: true }))
    return http
      .post<{ ok: boolean }>(`/gec/sessions/${id}/mistakes/${mistakeId}/review/undo`)
      .then((r) => r.data)
  },

  /** POST /gec/ops/unlock — 「平台运营」角色解锁验证（web 形态；配置了
   *  GEC_TABLES_UPDATE_TOKEN 时需匹配 token，否则 401）。桌面端本地单用户直接放行 */
  opsUnlock(token?: string): Promise<{ unlocked: boolean }> {
    if (inTauri) return Promise.resolve({ unlocked: true })
    return http
      .post<{ unlocked: boolean }>(
        '/gec/ops/unlock',
        {},
        token ? { headers: { 'X-Tables-Update-Token': token } } : undefined,
      )
      .then((r) => r.data)
  },

  /** PUT /gec/sessions/:id/archive — 归档 */
  archiveSession(id: string): Promise<{ session_id: string; status: string }> {
    return http.put<{ session_id: string; status: string }>(`/gec/sessions/${id}/archive`).then((r) => r.data)
  },

  /** PUT /gec/sessions/:id/restore — 恢复 */
  restoreSession(id: string): Promise<{ session_id: string; status: string }> {
    return http.put<{ session_id: string; status: string }>(`/gec/sessions/${id}/restore`).then((r) => r.data)
  },

  /** DELETE /gec/sessions/:id — 删除会话（级联删除历史；桌面端：invoke delete_session）
   *  错题移除、复习进度保留（全局记忆 global_mastery 不随会话删除） */
  deleteSession(id: string): Promise<{ deleted: boolean; session_id: string }> {
    if (inTauri)
      return tauri!
        .invoke('delete_session', { sessionId: id })
        .then(() => ({ deleted: true, session_id: id }))
    return http.delete<{ deleted: boolean; session_id: string }>(`/gec/sessions/${id}`).then((r) => r.data)
  },

  /** GET /gec/sessions/:id/analysis — 会话统一错误画像（错题本 + 习惯性错误同一投影） */
  getSessionAnalysis(id: string): Promise<SessionAnalysis> {
    if (inTauri)
      return tauri!.invoke('session_analysis', { sessionId: id }).then(
        (r) => r as SessionAnalysis,
      )
    return http.get<SessionAnalysis>(`/gec/sessions/${id}/analysis`).then((r) => r.data)
  },

  /** GET /gec/mistakes — 全局错题本（跨会话聚合；sessions_seen = 出现会话数）
   *  桌面端：invoke('global_mistakes')（同构） */
  listGlobalMistakes(): Promise<Mistake[]> {
    if (inTauri) return tauri!.invoke('global_mistakes').then((r) => r as Mistake[])
    return http.get<Mistake[]>('/gec/mistakes').then((r) => r.data)
  },

  /** GET /gec/review — 全局到期复习队列（跨会话；已掌握不进入）
   *  桌面端：invoke('global_review_queue')（同构） */
  listGlobalReviewQueue(): Promise<Mistake[]> {
    if (inTauri) return tauri!.invoke('global_review_queue').then((r) => r as Mistake[])
    return http.get<Mistake[]>('/gec/review').then((r) => r.data)
  },

  /** POST /gec/mistakes/:gid/review — 全局错题复习结果
   *  （FSRS 四键调度挂在错题键上：跨会话共享，删会话不丢，同一错误重现记忆复活）
   *  桌面端：invoke('review_global_mistake')（同构） */
  reviewGlobalMistake(gid: number, rating: ReviewRating): Promise<{ ok: boolean }> {
    if (inTauri)
      return tauri!.invoke('review_global_mistake', { gid, rating }).then(() => ({ ok: true }))
    return http.post<{ ok: boolean }>(`/gec/mistakes/${gid}/review`, { rating }).then((r) => r.data)
  },

  /** POST /gec/mistakes/:gid/review/undo — 撤销全局错题最近一次复习
   *  桌面端：invoke('undo_global_review')（同构） */
  undoGlobalReview(gid: number): Promise<{ ok: boolean }> {
    if (inTauri) return tauri!.invoke('undo_global_review', { gid }).then(() => ({ ok: true }))
    return http.post<{ ok: boolean }>(`/gec/mistakes/${gid}/review/undo`).then((r) => r.data)
  },

  /** GET /gec/stats — 学习统计（D1）：近 N 天逐日采纳/复习计数 + 评分分布 + 全时累计
   *  桌面端：invoke('global_stats')（同构） */
  getLearningStats(days = 30): Promise<LearningStats> {
    if (inTauri) return tauri!.invoke('global_stats', { days }).then((r) => r as LearningStats)
    return http.get<LearningStats>(`/gec/stats?days=${days}`).then((r) => r.data)
  },

  /** GET /gec/analysis — 全局统一错误画像（确认错误基准，跨会话，含掌握度摘要）
   *  桌面端：invoke('global_analysis')（同构） */
  getGlobalAnalysis(): Promise<SessionAnalysis> {
    if (inTauri) return tauri!.invoke('global_analysis').then((r) => r as SessionAnalysis)
    return http.get<SessionAnalysis>('/gec/analysis').then((r) => r.data)
  },

  /** GET /gec/settings — 运行时设置（HanLP 地址 + 离线开关 + 目录配置 + LLM 参数 + LLM 请求模式）
   *  桌面端：invoke('get_settings')（设置文件 > 环境变量 > 内置默认，桌面端默认离线） */
}
