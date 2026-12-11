/**
 * API 域：训练中心——样本池 / 重训练 / 词表应用 / 优化回合
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { ContributionResponse, OptimizationRound, RoundEvaluateResponse, RoundReport, TrainL3RetrainResponse, TrainLexiconApplyResponse, TrainLlmDataResponse, TrainPoolResponse, TrainRunSuggestionResponse, TrainingJobRow } from '../types'
import { http, inTauri, tauri } from './transport'

export const trainingApi = {
  // ─────────────────────────── 训练中心（P2） ───────────────────────────

  /** POST /gec/train/pool — 领域池构建（模型层反馈 + 飞轮样本 + 增强器） */
  trainBuildPool(body: { lang: string; clean_sentences?: string[] }): Promise<TrainPoolResponse> {
    if (inTauri) return tauri!.invoke('train_build_pool', { body }).then((r) => r as TrainPoolResponse)
    return http.post<TrainPoolResponse>('/gec/train/pool', body).then((r) => r.data)
  },

  /** POST /gec/train/llm-data — LLM 训练数据构建（SFT JSONL） */
  trainBuildLlmData(body: { lang: string; arm?: string }): Promise<TrainLlmDataResponse> {
    if (inTauri)
      return tauri!.invoke('train_build_llm_data', { body }).then((r) => r as TrainLlmDataResponse)
    return http.post<TrainLlmDataResponse>('/gec/train/llm-data', body).then((r) => r.data)
  },

  /** POST /gec/train/l3/retrain — L3 重训练（feature-model 飞轮） */
  trainRunL3Retrain(body: { lang: string }): Promise<TrainL3RetrainResponse> {
    if (inTauri)
      return tauri!.invoke('train_run_l3_retrain', { body }).then((r) => r as TrainL3RetrainResponse)
    return http.post<TrainL3RetrainResponse>('/gec/train/l3/retrain', body).then((r) => r.data)
  },

  /** POST /gec/train/lexicon/apply — 词表条件化入库（条件化排除条目） */
  trainApplyLexicon(
    body: {
      lang: string
      rule_id?: string
      words?: string[]
      suggestion_id?: number
      check_ablation?: boolean
    },
  ): Promise<TrainLexiconApplyResponse> {
    if (inTauri)
      return tauri!.invoke('train_apply_lexicon', { body }).then((r) => r as TrainLexiconApplyResponse)
    return http.post<TrainLexiconApplyResponse>('/gec/train/lexicon/apply', body).then((r) => r.data)
  },

  /** POST /gec/train/suggestion/:id/run — P1 → P2 消费入口（建议 → 训练作业） */
  trainRunSuggestion(suggestionId: number): Promise<TrainRunSuggestionResponse> {
    if (inTauri)
      return tauri!
        .invoke('train_run_suggestion', { body: { suggestion_id: suggestionId } })
        .then((r) => r as TrainRunSuggestionResponse)
    return http
      .post<TrainRunSuggestionResponse>(`/gec/train/suggestion/${suggestionId}/run`, {})
      .then((r) => r.data)
  },

  /** GET /gec/train/jobs — 训练作业列表（新 → 旧） */
  listTrainingJobs(
    lang?: string,
    status?: string,
    limit = 50,
  ): Promise<{ jobs: TrainingJobRow[] }> {
    if (inTauri)
      return tauri!
        .invoke('train_list_jobs', { lang, status, limit })
        .then((r) => r as { jobs: TrainingJobRow[] })
    const q = new URLSearchParams()
    if (lang) q.set('lang', lang)
    if (status) q.set('status', status)
    q.set('limit', String(limit))
    return http
      .get<{ jobs: TrainingJobRow[] }>(`/gec/train/jobs?${q.toString()}`)
      .then((r) => r.data)
  },

  /** GET /gec/train/job/:id — 训练作业详情 */
  getTrainingJob(id: number): Promise<{ job: TrainingJobRow }> {
    if (inTauri) return tauri!.invoke('train_get_job', { id }).then((r) => r as { job: TrainingJobRow })
    return http.get<{ job: TrainingJobRow }>(`/gec/train/job/${id}`).then((r) => r.data)
  },
  /** POST /gec/eval/contributions — 层级贡献测量（消融 Δ 常态化；桌面端：invoke eval_contributions） */
  evalContributions(body: {
    benchmark?: string | null
    split?: string | null
    arm?: string | null
    mode?: string | null
  }): Promise<ContributionResponse> {
    if (inTauri) return tauri!.invoke('eval_contributions', { body }).then((r) => r as ContributionResponse)
    return http.post<ContributionResponse>('/gec/eval/contributions', body).then((r) => r.data)
  },

  /** POST /gec/round/evaluate — 轮次自动评估（提案 或 「无需行动」）（桌面端：invoke round_evaluate） */
  roundEvaluate(body: { lang: string; report_id?: string | null }): Promise<RoundEvaluateResponse> {
    if (inTauri) return tauri!.invoke('round_evaluate', { body }).then((r) => r as RoundEvaluateResponse)
    return http.post<RoundEvaluateResponse>('/gec/round/evaluate', body).then((r) => r.data)
  },

  /** GET /gec/rounds — 轮次列表（新 → 旧）（桌面端：invoke round_list） */
  roundList(lang?: string, status?: string, limit = 50): Promise<{ rounds: OptimizationRound[] }> {
    if (inTauri)
      return tauri!.invoke('round_list', { lang, status, limit }).then((r) => r as { rounds: OptimizationRound[] })
    const q = new URLSearchParams()
    if (lang) q.set('lang', lang)
    if (status) q.set('status', status)
    q.set('limit', String(limit))
    return http.get<{ rounds: OptimizationRound[] }>(`/gec/rounds?${q.toString()}`).then((r) => r.data)
  },

  /** GET /gec/round/:id — 轮次详情（桌面端：invoke round_get） */
  roundGet(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_get', { id }).then((r) => r as { round: OptimizationRound })
    return http.get<{ round: OptimizationRound }>(`/gec/round/${id}`).then((r) => r.data)
  },

  /** POST /gec/round/:id/confirm — 人工确认门（proposed → confirmed）（桌面端：invoke round_confirm） */
  roundConfirm(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_confirm', { id }).then((r) => r as { round: OptimizationRound })
    return http.post<{ round: OptimizationRound }>(`/gec/round/${id}/confirm`, {}).then((r) => r.data)
  },

  /** POST /gec/round/:id/reject — 人工拒绝（proposed → rejected）（桌面端：invoke round_reject） */
  roundReject(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_reject', { id }).then((r) => r as { round: OptimizationRound })
    return http.post<{ round: OptimizationRound }>(`/gec/round/${id}/reject`, {}).then((r) => r.data)
  },

  /** POST /gec/round/:id/execute — 执行轮次动作（confirmed → running → 终态）（桌面端：invoke round_execute） */
  roundExecute(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_execute', { id }).then((r) => r as { round: OptimizationRound })
    return http.post<{ round: OptimizationRound }>(`/gec/round/${id}/execute`, {}).then((r) => r.data)
  },
  /** 轮次报告（聚合：背景 + 各动作完整作业结果 + 执行后测评证据） */
  roundReport(id: number): Promise<RoundReport> {
    if (inTauri) return tauri!.invoke('round_report', { id }).then((r) => r as RoundReport)
    return http.get<RoundReport>(`/gec/round/${id}/report`).then((r) => r.data)
  },

}
