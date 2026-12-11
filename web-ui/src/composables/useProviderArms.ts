/**
 * 外部端点（provider）臂 · 同批多臂 · 冒烟批次锁：端点清单加载、臂勾选、
 * 实调授权（换数据集重置）、历史命中提示。从 EvaluationCenter.vue 拆出。
 */
import { ref, computed, watch, type Ref } from 'vue'
import { api } from '../api/client'
import type { EvalReportSummary, EvalRunRequest, ProviderEndpointView } from '../types'

export type SmokePolicy = 'smoke_then_full' | 'smoke_only' | 'full'

export const SMOKE_POLICY_OPTIONS: { value: SmokePolicy; label: string }[] = [
  { value: 'smoke_then_full', label: '冒烟先行→全量' },
  { value: 'smoke_only', label: '仅冒烟' },
  { value: 'full', label: '直接全量' },
]

export function useProviderArms(deps: { form: Ref<EvalRunRequest>; reports: Ref<EvalReportSummary[]> }) {
  const smokePolicy = ref<SmokePolicy>('smoke_then_full')
  const providers = ref<ProviderEndpointView[]>([])
  /** 勾选的 provider 臂名集合（端点 arm_name = provider:<identity>[@实例]） */
  const providerSel = ref<string[]>([])
  /** 实调授权：每数据集一次显式批准（换数据集重置；批内不重复拦） */
  const providerApproved = ref(false)

  async function loadProviders() {
    try {
      providers.value = (await api.providersList()).endpoints
    } catch {
      /* 端点管理不可用（含桌面形态）：仅普通臂可用 */
    }
  }

  function toggleProviderArm(arm: string, on: boolean) {
    const s = new Set(providerSel.value)
    if (on) s.add(arm)
    else s.delete(arm)
    providerSel.value = [...s]
  }

  // 换数据集（基准/子集）→ 实调授权需重新显式确认
  watch(
    () => [deps.form.value.benchmark, deps.form.value.split],
    () => {
      providerApproved.value = false
    },
  )

  /** 历史命中：同 bench+split+臂已有报告 → 默认复用缓存不重复实调；fresh = 强制重调 */
  const providerReuseHint = computed(() => {
    if (!providerSel.value.length) return ''
    const hits = deps.reports.value.filter(
      (r) =>
        r.benchmark === deps.form.value.benchmark &&
        (r.split ?? null) === (deps.form.value.split ?? null) &&
        providerSel.value.includes(r.arm),
    )
    return hits.length
      ? `${hits.map((h) => h.arm).join('、')} 已有历史结果：默认复用（不重复实调）；需强制重调请勾 fresh`
      : ''
  })

  return {
    smokePolicy,
    providers,
    providerSel,
    providerApproved,
    loadProviders,
    toggleProviderArm,
    providerReuseHint,
  }
}
