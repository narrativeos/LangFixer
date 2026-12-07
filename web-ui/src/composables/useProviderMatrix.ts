/**
 * C03 provider 矩阵：当前基准同 gold digest 下每臂最新报告并排（增量列基于 current 基线）。
 * 从 EvaluationCenter.vue 拆出；只读投影，输入 = 历史报告列表 + 当前基准。
 */
import { ref, type Ref } from 'vue'
import { errMsg } from '../lib/err'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import type { LColumn } from '../ui'
import type { EvalCompareEntry, EvalReportSummary } from '../types'

export function useProviderMatrix(deps: {
  reports: Ref<EvalReportSummary[]>
  /** 当前表单选中的基准 id（导出闭包避免整个 form 依赖） */
  benchmark: () => string
}) {
  const matrixEntries = ref<EvalCompareEntry[]>([])
  const matrixLoading = ref(false)

  const matrixCols: LColumn<EvalCompareEntry>[] = [
    { key: 'arm', label: '臂' },
    { key: 'f_beta', label: 'Fβ', width: '80px', align: 'right' },
    { key: 'incremental_recall', label: '增量召回', width: '90px', align: 'right' },
    { key: 'incremental_fp', label: '增量 FP', width: '80px', align: 'right' },
    { key: 'latency_ms_p95', label: 'p95', width: '80px', align: 'right' },
    { key: 'consistency', label: '一致率', width: '80px', align: 'right' },
    { key: 'note', label: '备注', width: '170px' },
  ]

  async function runProviderMatrix() {
    const inBm = deps.reports.value.filter((r) => r.benchmark === deps.benchmark() && r.digest)
    if (!inBm.length) {
      toast('该基准还没有带 gold 指纹的报告；先发起一次评测', 'warn')
      return
    }
    // 报告列表新→旧：锁最新 digest（E5 跨版本拒比），每臂取最新一份
    const digest = inBm[0].digest
    const seen = new Set<string>()
    const ids: string[] = []
    for (const r of inBm) {
      if (r.digest !== digest || seen.has(r.arm)) continue
      seen.add(r.arm)
      ids.push(r.id)
    }
    matrixLoading.value = true
    try {
      const c = await api.evalCompare(ids)
      matrixEntries.value = c.reports
    } catch (e) {
      matrixEntries.value = []
      toast(`provider 矩阵生成失败：${errMsg(e)}`, 'danger')
    } finally {
      matrixLoading.value = false
    }
  }

  return { matrixEntries, matrixLoading, matrixCols, runProviderMatrix }
}
