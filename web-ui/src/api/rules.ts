/**
 * API 域：规则与词表——规则开关 / 自定义词 / 规则开关持久化 / 规则例句
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { AdoptResult, CustomWord, ExampleList, ListWordsResponse, PutTogglesResponse, RulesResponse, ToggleResponse } from '../types'
import { http, inTauri, tauri } from './transport'

export const rulesApi = {
  listRules(lang: string): Promise<RulesResponse> {
    if (inTauri) return tauri!.invoke('list_rules', { lang }).then((r) => r as RulesResponse)
    return http.get<RulesResponse>('/gec/rules', { params: { lang } }).then((r) => r.data)
  },

  /** GET /gec/knowledge/sources — 知识源注册表（桌面端：invoke knowledge_sources） */
  toggleRule(lang: string, id: string, enabled: boolean): Promise<ToggleResponse> {
    if (inTauri)
      return tauri!.invoke('toggle_rule', { lang, id, enabled }).then((r) => r as ToggleResponse)
    return http
      .put<ToggleResponse>(`/gec/rules/${encodeURIComponent(id)}/toggle`, null, {
        params: { lang, enabled },
      })
      .then((r) => r.data)
  },

  /** POST /gec/custom-words — 添加自定义词（桌面端：invoke add_custom_word） */
  addCustomWord(lang: string, word: string, reason?: string): Promise<CustomWord> {
    if (inTauri)
      return tauri!
        .invoke('add_custom_word', { lang, word, reason: reason ?? null })
        .then((r) => r as CustomWord)
    return http
      .post<CustomWord>('/gec/custom-words', { lang, word, reason: reason ?? '' })
      .then((r) => r.data)
  },

  /** GET /gec/custom-words?lang= — 列出自定义词（桌面端：invoke list_custom_words） */
  listCustomWords(lang: string): Promise<ListWordsResponse> {
    if (inTauri)
      return tauri!
        .invoke('list_custom_words', { lang })
        .then((r) => ({ lang, words: r as CustomWord[] }))
    return http.get<ListWordsResponse>('/gec/custom-words', { params: { lang } }).then((r) => r.data)
  },

  /** DELETE /gec/custom-words/:id — 删除自定义词（桌面端：invoke remove_custom_word） */
  removeCustomWord(id: number): Promise<void> {
    if (inTauri) return tauri!.invoke('remove_custom_word', { id }).then(() => undefined)
    return http.delete(`/gec/custom-words/${id}`).then(() => undefined)
  },

  /** POST /gec/llm-feedback — LLM 兜底结果反馈（采纳/拒绝）（桌面端：invoke llm_feedback）
   *  采纳返回 `AdoptResult`（`via: 'rule'` 规则分支 / `via: 'knowledge'` 知识分支）；
   *  拒绝返回 `{ action: 'reject', message, word_id? }` */
  putRuleToggles(lang: string, toggles: Record<string, boolean>): Promise<PutTogglesResponse> {
    if (inTauri)
      return tauri!.invoke('put_toggles', { lang, toggles }).then((r) => r as PutTogglesResponse)
    return http
      .put<PutTogglesResponse>(`/gec/rules/${lang}/toggles`, { toggles })
      .then((r) => r.data)
  },

  /** GET /gec/rules/:id/examples — 规则示例对分页列表（桌面端：invoke list_rule_examples） */
  listRuleExamples(
    lang: string,
    id: string,
    page = 1,
    pageSize = 50,
  ): Promise<ExampleList> {
    if (inTauri)
      return tauri!
        .invoke('list_rule_examples', { lang, id, page, pageSize })
        .then((r) => r as ExampleList)
    return http
      .get<ExampleList>(`/gec/rules/${encodeURIComponent(id)}/examples`, {
        params: { lang, page, page_size: pageSize },
      })
      .then((r) => r.data)
  },

  /** POST /gec/sessions — 创建会话 */
}
