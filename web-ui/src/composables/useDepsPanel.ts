/**
 * 依赖服务（服务端启动自检 + 监督器主动拉起；GET/POST /gec/deps）：设置面板「依赖服务」段。
 * 拉不起来的不能静默：逐项展示原因，并提供「拉起服务」/「其他机器地址」两条补救路径。
 * 挂载即拉一次快照（设置面板打开就看到全景）。
 */
import { ref, onMounted } from 'vue'
import { errMsg } from '../lib/err'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import { useGecStore } from '../stores/gec'
import type { DepStatus } from '../types'

const DEP_STATE_TEXT: Record<DepStatus['state'], string> = {
  ok: '就绪',
  starting: '拉起中…',
  failed: '不可用',
  skipped: '已跳过（资源不足）',
  off: '未启用 / 未配置',
  pending: '未探测',
}
const DEP_STATE_TONE: Record<DepStatus['state'], 'ok' | 'warn' | 'danger' | 'neutral'> = {
  ok: 'ok',
  starting: 'warn',
  failed: 'danger',
  skipped: 'warn',
  off: 'neutral',
  pending: 'neutral',
}
const DEP_DOT_TONE: Record<DepStatus['state'], 'ok' | 'warn' | 'danger' | 'muted'> = {
  ok: 'ok',
  starting: 'warn',
  failed: 'danger',
  skipped: 'warn',
  off: 'muted',
  pending: 'muted',
}

export function useDepsPanel() {
  const store = useGecStore()
  const depsBusy = ref<Record<string, boolean>>({})
  const depsMsg = ref<Record<string, string>>({})
  const depsAlt = ref<Record<string, string>>({})
  const depsRecheck = ref(false)

  async function refreshDeps() {
    await store.loadDeps()
  }

  async function recheckDeps() {
    depsRecheck.value = true
    try {
      await api.recheckDeps()
    } catch (e) {
      toast(`重新探测失败：${errMsg(e)}`, 'warn')
    } finally {
      await refreshDeps()
      depsRecheck.value = false
    }
  }

  async function startDep(d: DepStatus) {
    depsBusy.value[d.id] = true
    depsMsg.value[d.id] = '正在拉起（侧车模型加载可能需要 1–2 分钟）…'
    try {
      const item = await api.startDep(d.id)
      depsMsg.value[d.id] = item.state === 'ok' ? '已就绪' : item.reason || '拉起未完成'
    } catch (e) {
      depsMsg.value[d.id] = `拉起失败：${errMsg(e)}`
    } finally {
      await refreshDeps()
      depsBusy.value[d.id] = false
    }
  }

  /** 拉不起来时的另一条路：该服务部署在其他机器 → 保存新地址（设置侧会自动重探） */
  async function saveDepEndpoint(d: DepStatus) {
    const v = (depsAlt.value[d.id] || '').trim()
    if (!v) return
    depsBusy.value[d.id] = true
    depsMsg.value[d.id] = '地址已保存，正在探测…'
    try {
      await api.updateSettings(
        d.id === 'decision' ? { decision: { endpoint: v } } : { l3: { endpoint: v } },
      )
      // 服务端保存后会后台自动重探该项，稍候读快照
      await new Promise((r) => setTimeout(r, 1500))
    } catch (e) {
      depsMsg.value[d.id] = `保存失败：${errMsg(e)}`
    } finally {
      await refreshDeps()
      depsBusy.value[d.id] = false
    }
  }

  onMounted(() => {
    void refreshDeps()
  })

  return {
    depsBusy,
    depsMsg,
    depsAlt,
    depsRecheck,
    DEP_STATE_TEXT,
    DEP_STATE_TONE,
    DEP_DOT_TONE,
    refreshDeps,
    recheckDeps,
    startDep,
    saveDepEndpoint,
  }
}
