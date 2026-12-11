/**
 * API 域：学习知识管理（向量召回）与 L3 特征模型训练飞轮
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { L3FlywheelStatus, L3RetrainResult, LearnedKnowledge } from '../types'
import { http, inTauri, tauri } from './transport'

export const learnedApi = {
  // ─── 学习知识管理（向量召回） ─────────────────────────────────────────────

  /** GET /gec/learned-knowledge?lang= — 列出指定语言的学习知识条目 */
  listLearnedKnowledge(lang: string): Promise<LearnedKnowledge[]> {
    if (inTauri) return tauri!.invoke('list_learned_knowledge', { lang }).then((r) => r as LearnedKnowledge[])
    return http.get<LearnedKnowledge[]>('/gec/learned-knowledge', { params: { lang } }).then((r) => r.data)
  },

  /** POST /gec/learned-knowledge — 添加学习知识条目（自动生成嵌入向量） */
  addLearnedKnowledge(body: {
    lang: string
    text: string
    error_type: string
    correction: string
    source?: string
  }): Promise<{ id: number }> {
    if (inTauri)
      return tauri!
        .invoke('add_learned_knowledge', {
          lang: body.lang,
          text: body.text,
          errorType: body.error_type,
          correction: body.correction,
          source: body.source ?? 'manual',
        })
        .then((r) => ({ id: r as number }))
    return http.post<{ id: number }>('/gec/learned-knowledge', body).then((r) => r.data)
  },

  /** DELETE /gec/learned-knowledge/:id — 删除指定知识条目 */
  removeLearnedKnowledge(id: number): Promise<{ ok: boolean }> {
    if (inTauri) return tauri!.invoke('remove_learned_knowledge', { id }).then(() => ({ ok: true }))
    return http.delete<{ ok: boolean }>(`/gec/learned-knowledge/${id}`).then((r) => r.data)
  },

  // ─── L3 特征模型训练飞轮（三期闭环：确认样本汇入 → 积累提醒 → 重训练） ───

  /** POST /gec/l3/collect — 采集一条飞轮样本（采纳 LLM 错误 = 正样本；干净句 = 负样本）
   *  非阻断：失败仅 console.warn，不抛错 */
  async l3Collect(body: {
    lang: string
    text: string
    label?: number
    error_type?: string
    source?: string
  }): Promise<{ added: boolean; total: number } | null> {
    try {
      if (inTauri)
        return (await tauri!.invoke('l3_collect', {
          lang: body.lang,
          text: body.text,
          label: body.label ?? 1,
          errorType: body.error_type ?? null,
          source: body.source ?? null,
        })) as { added: boolean; total: number }
      return await http.post<{ added: boolean; total: number }>('/gec/l3/collect', body).then((r) => r.data)
    } catch (e) {
      console.warn('[l3-flywheel] 样本采集失败（不影响主流程）', e)
      return null
    }
  },

  /** GET /gec/l3/status?lang= — 飞轮状态（样本数 + 上次重训练 + 当前模型 F1） */
  l3Status(lang: string): Promise<L3FlywheelStatus> {
    if (inTauri)
      return tauri!.invoke('l3_status', { lang }).then((r) => r as L3FlywheelStatus)
    return http.get<L3FlywheelStatus>('/gec/l3/status', { params: { lang } }).then((r) => r.data)
  },

  /** POST /gec/l3/retrain — 触发重训练（合并样本 → 重训练 → dev 评测 → 热切换） */
  l3Retrain(lang: string): Promise<L3RetrainResult> {
    if (inTauri)
      return tauri!.invoke('l3_retrain', { lang }).then((r) => r as L3RetrainResult)
    return http.post<L3RetrainResult>('/gec/l3/retrain', { lang }).then((r) => r.data)
  },

  /** POST /gec/feedback — 检测结果统一采纳 / 放弃（全部来源层）（桌面端：invoke error_feedback）
   *  采纳：llm → 规则蒸馏 / 知识 / anomaly；rule → 确认 + 示例补强；模型层 → 蒸馏 + L3 正样本；
   *  放弃：白名单 + 反馈留痕 + 反思报告（诊断 + 可执行建议）+ 模型层 L3 负样本 */
}
