/**
 * 评测报告取数面：当前报告 / 报告头副标题 / A/B 对比两份报告的加载。
 * 从 EvaluationCenter.vue 拆出；自身无外部依赖（历史列表在 useEvalReports）。
 */
import { ref, computed } from 'vue'
import { errMsg } from '../lib/err'
import { formatWhen } from '../lib/format'
import { digest8 } from '../lib/evalDisplay'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import type { EvalReport } from '../types'

export function useEvalReportView() {
  const report = ref<EvalReport | null>(null)

  async function loadReport(id: string) {
    try {
      report.value = await api.getEvalReport(id)
    } catch (e) {
      toast(`报告加载失败：${errMsg(e)}`, 'danger')
    }
  }

  /** 报告头副标题：相对时间/句数/标准答案修改处数 + 数据集封存物 name@version·digest */
  const reportDesc = computed(() => {
    const r = report.value
    if (!r) return ''
    const ds = r.dataset ? ` · ${r.dataset.name}@${r.dataset.version} digest=${digest8(r.dataset.digest)}` : ''
    return `${formatWhen(r.ts)} · ${r.n_sentences} 句 · 标准答案修改 ${r.n_gold_edits} 处` + ds
  })

  // A/B 对比：选两份报告并排 diff
  const compareA = ref('')
  const compareB = ref('')
  const reportA = ref<EvalReport | null>(null)
  const reportB = ref<EvalReport | null>(null)

  async function loadCompare() {
    if (!compareA.value || !compareB.value) return
    try {
      reportA.value = await api.getEvalReport(compareA.value)
      reportB.value = await api.getEvalReport(compareB.value)
    } catch (e) {
      toast(`对比加载失败：${errMsg(e)}`, 'danger')
    }
  }

  return { report, loadReport, reportDesc, compareA, compareB, reportA, reportB, loadCompare }
}
