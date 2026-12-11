/**
 * 评测任务轮询核心：job / running 状态 + 单臂轮询到落地 + 卸载清理。
 * 从 EvaluationCenter.vue 拆出。
 *
 * 与组件的边界：轮询落地的善后（取报告 / 刷新历史列表）经 deps.afterArmDone 回调；
 * 多臂循环的发起前复位（resetArmState）与中止查询（isAborted）由调用方显式驱动。
 */
import { ref, onBeforeUnmount } from 'vue'
import { errMsg } from '../lib/err'
import { api } from '../api/client'
import type { EvalJob, EvalRunRequest } from '../types'

export function useEvalJob(deps: {
  /** 单臂轮询到 done 后的善后：按报告 id 取报告、刷新列表 */
  afterArmDone: (reportId: string | null | undefined) => Promise<void>
}) {
  const job = ref<EvalJob | null>(null)
  const running = ref(false)
  let pollTimer: number | null = null
  let pollAborted = false

  /** 单臂轮询 Promise 化（复用 pollTimer，卸载清理语义不变） */
  function pollJob(id: string): Promise<EvalJob> {
    return new Promise((resolve, reject) => {
      const step = () => {
        api
          .evalJob(id)
          .then((j) => {
            job.value = j
            if (j.status === 'done') resolve(j)
            else if (j.status === 'error') reject(new Error(j.error || '评测失败'))
            else if (pollAborted) reject(new Error('页面已离开，停止进度轮询'))
            else pollTimer = window.setTimeout(step, 3000)
          })
          .catch((e) => reject(new Error(`进度查询失败：${errMsg(e)}`)))
      }
      step()
    })
  }

  /** 单臂发起 + 轮询到落地：startRun 的多臂循环与离线臂共用；running / 清报告前置由调用方包办 */
  async function pollRun(body: EvalRunRequest, totalSamples: number) {
    const r = await api.runEval(body)
    job.value = {
      id: r.job_id,
      status: 'pending',
      progress: { done: 0, total: totalSamples },
      created_at: new Date().toISOString(),
    }
    const j = await pollJob(r.job_id)
    await deps.afterArmDone(j.report_id)
  }

  /** 多臂循环发起前复位中止位 */
  function resetArmState() {
    pollAborted = false
  }
  function isAborted(): boolean {
    return pollAborted
  }

  onBeforeUnmount(() => {
    pollAborted = true
    if (pollTimer) window.clearTimeout(pollTimer)
  })

  return { job, running, pollJob, pollRun, resetArmState, isAborted }
}
