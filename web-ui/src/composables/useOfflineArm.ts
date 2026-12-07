/**
 * 离线臂（文件臂）：无 API 厂商的任务包导出 / 交付物回收 / 台账 / 下载 / 跑臂
 * （docs/EVAL_PROVIDERS.md §9）。从 EvaluationCenter.vue 拆出。
 *
 * 与评测运行核心的边界：跑臂只经 `deps.launchArm` 发起（组件侧包办 running / 中止轮询 /
 * 清报告的前置与轮询本体）；X04 已跑过提醒、X05 回收被拒两个横幅 ref 由组件持有、这里读写。
 */
import { ref, computed, type Ref } from 'vue'
import { errMsg } from '../lib/err'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import type { EvalRunRequest, OfflineIngestResult, OfflineRun } from '../types'

export interface OfflineRunRow extends OfflineRun {
  orun_id: string
}

interface OfflineArmDeps {
  /** 导出任务包跟随评测表单的 benchmark / split */
  form: Ref<EvalRunRequest>
  /** X04 已跑过提醒（导出命中） */
  dupReminder: Ref<boolean>
  /** X05 回收被拒（gold 已发新版） */
  rejectNotice: Ref<boolean>
  /** 发起单臂并盯到报告落地（失败抛错，由本 composable 统一 toast） */
  launchArm: (body: EvalRunRequest, totalSamples: number) => Promise<void>
  /** 跑臂完成的跨 tab 跳转（activeTab 归组件；台账子视图这里自己切） */
  onArmDone: () => void
}

export function useOfflineArm(deps: OfflineArmDeps) {
  const offlineRunsMap = ref<Record<string, OfflineRun>>({})
  const offlineBusy = ref(false)
  const offlineIngestBusy = ref(false)
  const offlineVendor = ref('')
  const offlineConfirm = ref(false)
  const offlineForce = ref(false)
  const offlineLast = ref<OfflineIngestResult | null>(null)
  const offlineFileEl = ref<HTMLInputElement | null>(null)
  /** 当前要点回收的任务包（文件选择器回调时定位目标行；O02 回收按钮的可用性依此） */
  const offlineIngestTarget = ref('')
  /** 离线厂商 tab 内子视图：hub = V00 场景选择（根屏）/ vendors = V01 已接入列表 /
   *  guide = V02 接入指引 / ledger = O01 台账 / ingest = O02 回收 / run = O03 跑臂 */
  const offlineView = ref<'hub' | 'vendors' | 'guide' | 'ledger' | 'ingest' | 'run'>('hub')
  /** 离线臂正在跑的厂商名（O03 标题 / 配置行用） */
  const runningOfflineVendor = ref('')
  const downloadingPackage = ref(false)

  const offlineRunList = computed<OfflineRunRow[]>(() =>
    Object.entries(offlineRunsMap.value)
      .map(([orun_id, r]) => ({ orun_id, ...r }))
      .sort((a, b) => (a.exported_at < b.exported_at ? 1 : -1)),
  )

  async function loadOfflineRuns() {
    try {
      offlineRunsMap.value = await api.offlineRuns()
    } catch {
      /* 测评服务未运行：离线台账置空不弹错（X01 横幅统一提示） */
      offlineRunsMap.value = {}
    }
  }

  async function exportOfflinePackage() {
    offlineBusy.value = true
    try {
      const r = await api.offlineExport({
        benchmark: deps.form.value.benchmark,
        split: deps.form.value.split || null,
        confirm: offlineConfirm.value,
      })
      toast(`任务包已导出：${r.n_samples} 句——台账行内「下载任务包」取 task.docx 交厂商`, 'ok')
      deps.dupReminder.value = false
      await loadOfflineRuns()
    } catch (e) {
      const m = errMsg(e)
      if (m.includes('已跑过提醒')) {
        deps.dupReminder.value = true // X04：O01 内横幅（重发=新批 / 取消）
      } else toast(`任务包导出失败：${m}`, 'danger')
    } finally {
      offlineBusy.value = false
    }
  }

  /** File → base64（DataURL 截头部；docx 几 MB 量级，不走 octet-stream 是为了复用 JSON 转发代理） */
  function fileToBase64(file: File): Promise<string> {
    return new Promise((resolve, reject) => {
      const fr = new FileReader()
      fr.onload = () => {
        const s = String(fr.result)
        resolve(s.slice(s.indexOf(',') + 1))
      }
      fr.onerror = () => reject(fr.error ?? new Error('文件读取失败'))
      fr.readAsDataURL(file)
    })
  }

  function pickOfflineArtifact(orunId: string) {
    offlineIngestTarget.value = orunId
    offlineFileEl.value?.click()
  }

  async function onOfflineArtifactPicked(ev: Event) {
    const input = ev.target as HTMLInputElement
    const file = input.files?.[0]
    input.value = ''
    if (!file || !offlineIngestTarget.value) return
    offlineIngestBusy.value = true
    try {
      const r = await api.offlineIngest({
        orun_id: offlineIngestTarget.value,
        vendor: offlineVendor.value.trim() || 'vendor',
        artifact_base64: await fileToBase64(file),
        force: offlineForce.value,
      })
      offlineLast.value = r
      deps.rejectNotice.value = false
      toast(
        `回收完成：${r.vendor} 提案 ${r.n_proposals} 条 · 降级 ${r.downgraded} · 无署名 ${r.unattributed} · 锚点窗口 ${r.windows}（臂 ${r.arm}）`,
        'ok',
      )
      await loadOfflineRuns()
    } catch (e) {
      const m = errMsg(e)
      if (m.includes('已发新版')) deps.rejectNotice.value = true // X05：force 强行回收 / 取消
      else toast(`交付物回收失败：${m}`, 'danger')
    } finally {
      offlineIngestBusy.value = false
    }
  }

  /** file:<vendor> 臂打分：与在线臂同管道；离线臂零实调，冒烟策略直接 full */
  async function runOfflineArm(run: OfflineRunRow, vendor: string) {
    runningOfflineVendor.value = vendor
    const body: EvalRunRequest = {
      benchmark: run.benchmark,
      split: run.split ?? null,
      arm: `file:${vendor}`,
      mode: 'capability',
      subset: null,
      seed: 42,
      workers: 8,
      smoke_policy: 'full',
    }
    try {
      await deps.launchArm(body, run.n_samples)
      offlineView.value = 'ledger'
      deps.onArmDone() // O03 → E03：离线臂完成直接看报告
    } catch (e) {
      toast(`离线臂评测发起失败：${errMsg(e)}`, 'danger')
    }
  }

  /** 离线台账 → 回收交付物（O02） */
  function openIngest(orunId: string) {
    offlineIngestTarget.value = orunId
    offlineView.value = 'ingest'
  }

  /** 离线台账「下载任务包」→ task.docx 进浏览器下载（web blob / 桌面 base64 在 client 抹平） */
  async function downloadPackage(orunId: string) {
    downloadingPackage.value = true
    try {
      await api.offlinePackageDownload(orunId)
    } catch (e) {
      toast(`任务包下载失败：${errMsg(e)}`, 'danger')
    } finally {
      downloadingPackage.value = false
    }
  }

  /** 离线台账「跑 file:<vendor>」→ 跑臂屏（O03） */
  function runArmFromLedger(row: OfflineRunRow, vendor: string) {
    runningOfflineVendor.value = vendor
    offlineView.value = 'run'
    void runOfflineArm(row, vendor)
  }

  /** 回收成功（O02）→ 跑离线臂（O03） */
  function runIngestedArm(vendor: string) {
    const run = offlineRunsMap.value[offlineIngestTarget.value]
    if (!run) return
    runningOfflineVendor.value = vendor
    offlineView.value = 'run'
    void runOfflineArm({ orun_id: offlineIngestTarget.value, ...run }, vendor)
  }

  /** X04「重发=新批」：勾 confirm 后重导 */
  function reexportAsNewBatch() {
    offlineConfirm.value = true
    deps.dupReminder.value = false
    void exportOfflinePackage()
  }

  /** X05「force 强行回收」：勾 force 后重选 .docx */
  function forceReingest() {
    offlineForce.value = true
    deps.rejectNotice.value = false
    offlineFileEl.value?.click()
  }

  return {
    offlineView,
    runningOfflineVendor,
    offlineRunsMap,
    offlineBusy,
    offlineIngestBusy,
    offlineVendor,
    offlineConfirm,
    offlineForce,
    offlineLast,
    offlineFileEl,
    offlineIngestTarget,
    downloadingPackage,
    offlineRunList,
    loadOfflineRuns,
    exportOfflinePackage,
    pickOfflineArtifact,
    onOfflineArtifactPicked,
    openIngest,
    downloadPackage,
    runArmFromLedger,
    runIngestedArm,
    reexportAsNewBatch,
    forceReingest,
  }
}
