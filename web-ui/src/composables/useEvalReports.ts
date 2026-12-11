import { ref } from 'vue'
import { api } from '../api/client'
import { errMsg } from '../lib/err'
import { toast } from '../ui'
import type { EvalReportSummary } from '../types'

/**
 * 历史测评报告列表（api.listEvalReports）共享拉取：测评中心「历史报告」与
 * 进化中心「贡献与轮次」的数据来源。每次调用返回独立 refs（同 useErrorFeedback
 * 模式）——两视图互斥挂载，不跨视图共享状态。
 */
export function useEvalReports() {
  const reports = ref<EvalReportSummary[]>([])
  const reportsLoading = ref(false)

  async function loadReports() {
    reportsLoading.value = true
    try {
      const r = await api.listEvalReports()
      reports.value = r.reports
    } catch (e) {
      toast(`报告列表加载失败（测评服务未运行？）：${errMsg(e)}`, 'warn')
    } finally {
      reportsLoading.value = false
    }
  }

  return { reports, reportsLoading, loadReports }
}