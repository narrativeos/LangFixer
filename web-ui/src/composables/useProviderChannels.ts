/**
 * 外部审校渠道（第五批 provider-workflow）：设置面板独立段。
 * 保存走 PUT /gec/providers/channel，不搭底部「保存设置」（那是 PUT /gec/settings）；
 * 工作台普通用户可用，以 caps.proofreading 门控，不要求 ops 解锁。
 * 挂载即加载（渠道执行面只在 Web 形态提供，桌面端不外呼）。
 */
import { computed, ref, onMounted } from 'vue'
import { errMsg } from '../lib/err'
import { api, isTauri } from '../api/client'
import { useGecStore } from '../stores/gec'
import type { ProviderChannelSettings, ProviderEndpointView } from '../types'

export function useProviderChannels() {
  const store = useGecStore()
  const channelDraft = ref<ProviderChannelSettings | null>(null)
  const channelEndpoints = ref<ProviderEndpointView[]>([])
  const channelSaving = ref(false)
  const channelSavedMsg = ref('')
  const channelError = ref('')

  const channelFormOptions: { value: ProviderChannelSettings['form']; label: string }[] = [
    { value: 'parallel', label: '全文平级（每句都送）' },
    { value: 'fallback', label: '灰区分流（只送灰区句）' },
    { value: 'both', label: '两者并存' },
  ]
  const channelStrategyOptions: { value: ProviderChannelSettings['strategy']; label: string }[] = [
    { value: 'suggest', label: '仅建议（独报只入列，不自动替换）' },
    { value: 'consensus', label: '共识加强（命中已有行只提升共识）' },
    { value: 'gray_fill', label: '灰区补位（只补灰区句的缺失）' },
  ]
  const channelFallbackOptions: { value: ProviderChannelSettings['fallback_mode']; label: string }[] = [
    { value: 'llm_backfill', label: 'LLM 兜底最后（端点优先进兜底位）' },
    { value: 'dual', label: '双通道（按采样% LLM ∥ 端点）' },
    { value: 'provider_first', label: '端点优先（LLM 只补端点不可用）' },
  ]

  /** 渠道草稿里的数字字段：原生 number 输入永远回 string，同 numRef 包一层 */
  function channelNum(key: 'llm_sample_pct' | 'per_doc_limit' | 'daily_budget') {
    return computed({
      get: () => String(channelDraft.value?.[key] ?? 0),
      set: (v: string) => {
        const n = Number(v)
        if (channelDraft.value && v !== '' && Number.isFinite(n)) channelDraft.value[key] = n
      },
    })
  }
  const channelSamplePct = channelNum('llm_sample_pct')
  const channelPerDoc = channelNum('per_doc_limit')
  const channelDailyBudget = channelNum('daily_budget')

  function toggleChannelEndpoint(id: string, on: boolean) {
    const d = channelDraft.value
    if (!d) return
    d.endpoints = on ? [...new Set([...d.endpoints, id])] : d.endpoints.filter((x) => x !== id)
  }

  async function loadChannel() {
    if (isTauri) return
    channelError.value = ''
    try {
      channelDraft.value = await api.providersChannelGet()
    } catch (e) {
      channelDraft.value = null
      channelError.value = errMsg(e)
      return
    }
    // 端点清单只用于勾选展示；拉不到不阻断设置（退化为裸 id 列表）
    try {
      channelEndpoints.value = (await api.providersList()).endpoints
    } catch {
      channelEndpoints.value = []
    }
  }

  async function saveChannel() {
    const d = channelDraft.value
    if (!d || channelSaving.value) return
    channelSaving.value = true
    channelSavedMsg.value = ''
    channelError.value = ''
    try {
      channelDraft.value = await api.providersChannelSet(d)
      // 同步工作台懒加载缓存：下一批检测的渠道钩子立即用新设置
      store.channel.settings = channelDraft.value
      channelSavedMsg.value = '已保存，下一批检测即生效'
    } catch (e) {
      channelError.value = errMsg(e)
    } finally {
      channelSaving.value = false
    }
  }

  onMounted(() => {
    void loadChannel()
  })

  return {
    channelDraft,
    channelEndpoints,
    channelSaving,
    channelSavedMsg,
    channelError,
    channelFormOptions,
    channelStrategyOptions,
    channelFallbackOptions,
    channelSamplePct,
    channelPerDoc,
    channelDailyBudget,
    toggleChannelEndpoint,
    saveChannel,
  }
}
