/**
 * API 域：测评中心——评测任务 / 报告 / 对比 / 层级 / 离线臂任务包
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { EvalCompareResponse, EvalJob, EvalLayersResponse, EvalReport, EvalReportSummary, EvalRunRequest, OfflineExportResult, OfflineIngestResult, OfflineRun } from '../types'
import { BinaryPayload, b64ToBlob, http, inTauri, normalizeBlobError, tauri } from './transport'

export const evalApi = {
  // ─── 测评中心（进化中心 P0：层级归因 + 消融 + A/B + 漏斗） ───

  /** POST /gec/eval/run — 发起评测任务（返回 job_id；桌面端：invoke run_eval） */
  runEval(body: EvalRunRequest): Promise<{ job_id: string; status: string }> {
    if (inTauri)
      return tauri!.invoke('run_eval', { body }).then((r) => r as { job_id: string; status: string })
    return http.post<{ job_id: string; status: string }>('/gec/eval/run', body).then((r) => r.data)
  },

  /** GET /gec/eval/job/:id — 评测任务进度（轮询；桌面端：invoke eval_job） */
  evalJob(id: string): Promise<EvalJob> {
    if (inTauri) return tauri!.invoke('eval_job', { id }).then((r) => r as EvalJob)
    return http.get<EvalJob>(`/gec/eval/job/${id}`).then((r) => r.data)
  },

  /** GET /gec/eval/reports — 历史报告列表（桌面端：invoke list_eval_reports） */
  listEvalReports(): Promise<{ reports: EvalReportSummary[] }> {
    if (inTauri)
      return tauri!.invoke('list_eval_reports').then((r) => r as { reports: EvalReportSummary[] })
    return http.get<{ reports: EvalReportSummary[] }>('/gec/eval/reports').then((r) => r.data)
  },

  /** GET /gec/eval/report/:id — 报告详情（桌面端：invoke get_eval_report） */
  getEvalReport(id: string): Promise<EvalReport> {
    if (inTauri) return tauri!.invoke('get_eval_report', { id }).then((r) => r as EvalReport)
    return http.get<EvalReport>(`/gec/eval/report/${id}`).then((r) => r.data)
  },

  /** GET /gec/eval/compare?ids=a,b — 并排对比（E5 门：gold 指纹不一致/缺失即 400；
   *  附带 keys 侧文件时的基线增量列；桌面端不分发评测档案，明确报不支持） */
  evalCompare(ids: string[]): Promise<EvalCompareResponse> {
    if (inTauri)
      return Promise.reject(new Error('桌面端不分发评测报告档案；请在 Web / 网关形态使用并排对比'))
    return http
      .get<EvalCompareResponse>('/gec/eval/compare', { params: { ids: ids.join(',') } })
      .then((r) => r.data)
  },

  /** GET /gec/eval/layers — 各层贡献度报告（服务端直读报告档案，不需测评服务；
   *  桌面端不随包分发评测档案，明确报不支持而非静默空列表） */
  getEvalLayers(): Promise<EvalLayersResponse> {
    if (inTauri)
      return Promise.reject(new Error('桌面端不分发评测报告档案；请在 Web / 网关形态查看各层贡献度'))
    return http.get<EvalLayersResponse>('/gec/eval/layers').then((r) => r.data)
  },

  // ─── 离线臂（文件臂）：无 API 厂商的任务包导出 / 交付物回收 / 台账 ───

  /** POST /gec/eval/offline/export — 导出任务包（桌面端：invoke offline_export） */
  offlineExport(body: {
    benchmark: string
    split?: string | null
    confirm?: boolean
  }): Promise<OfflineExportResult> {
    if (inTauri) return tauri!.invoke('offline_export', { body }).then((r) => r as OfflineExportResult)
    return http.post<OfflineExportResult>('/gec/eval/offline/export', body).then((r) => r.data)
  },

  /** POST /gec/eval/offline/ingest — 回收厂商回传 .docx（base64；桌面端：invoke offline_ingest） */
  offlineIngest(body: {
    orun_id: string
    vendor: string
    artifact_base64: string
    force?: boolean
  }): Promise<OfflineIngestResult> {
    if (inTauri) return tauri!.invoke('offline_ingest', { body }).then((r) => r as OfflineIngestResult)
    return http.post<OfflineIngestResult>('/gec/eval/offline/ingest', body).then((r) => r.data)
  },

  /** GET /gec/eval/offline/runs — 离线任务包台账（桌面端：invoke offline_runs） */
  offlineRuns(): Promise<Record<string, OfflineRun>> {
    if (inTauri) return tauri!.invoke('offline_runs').then((r) => r as Record<string, OfflineRun>)
    return http.get<Record<string, OfflineRun>>('/gec/eval/offline/runs').then((r) => r.data)
  },

  /** GET /gec/eval/offline/package/:id — 任务包下载：web 端 blob 附件（文件名取
   *  content-disposition）；桌面端 invoke offline_package → base64 还原 Blob
   *  （传输差异与 media 侧同口径抹平） */
  async offlinePackageDownload(orunId: string): Promise<void> {
    let blob: Blob
    let filename = `task-${orunId}.docx`
    try {
      if (inTauri) {
        const p = (await tauri!.invoke('offline_package', { orunId })) as BinaryPayload
        blob = b64ToBlob(p)
      } else {
        const resp = await http.get(
          `/gec/eval/offline/package/${encodeURIComponent(orunId)}`,
          { responseType: 'blob' },
        )
        blob = resp.data as Blob
        const disposition = String(resp.headers?.['content-disposition'] ?? '')
        const match = disposition.match(/filename="?([^";]+)"?/)
        if (match?.[1]) filename = match[1]
      }
    } catch (e) {
      throw await normalizeBlobError(e)
    }
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    a.click()
    URL.revokeObjectURL(url)
  },

}
