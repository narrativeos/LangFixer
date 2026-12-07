/**
 * 厂商评测（design-flow: vendor-eval-scenarios · V00 场景选择 / V01 列表 / V02 指引 /
 * V04 注记）的只读投影：可实调判定 / 已接入列表行 / 台账统计 / 场景注记。
 * 从 EvaluationCenter.vue 拆出；输入全部是既有 ref（端点 / 离线台账 / 报告），自身无状态
 * （X07 展开的端点 id 除外）。
 */
import { ref, computed, type Ref } from 'vue'
import type { LColumn } from '../ui'
import type { EvalReport, EvalReportSummary, ProviderEndpointView } from '../types'
import type { OfflineRunRow } from './useOfflineArm'

interface VendorEvalDeps {
  providers: Ref<ProviderEndpointView[]>
  offlineRunList: Ref<OfflineRunRow[]>
  reports: Ref<EvalReportSummary[]>
  report: Ref<EvalReport | null>
}

export function useVendorEval(deps: VendorEvalDeps) {
  /** 可实调判定（V00 计数 / 卡 A 标签 / V01 行状态共用）：上线 + 探测过 + 熔断未开 */
  function vendorEvaluable(ep: ProviderEndpointView): boolean {
    return ep.enabled && ep.gate_passed && ep.breaker_state !== 'open'
  }
  /** V00 卡 A 状态行：可评测端点数 */
  const vendorEvaluableCount = computed(() => deps.providers.value.filter(vendorEvaluable).length)
  /** V00 卡 A 每端点标签的悬停解释 */
  function vendorTagTitle(ep: ProviderEndpointView): string {
    if (!ep.enabled) return '端点已下线，评测不会调用'
    if (!ep.gate_passed) return '已上线但 E6 探测未通过，实调会被门禁拦下'
    if (ep.breaker_state === 'open') return '连续失败触发熔断，调用被暂时拦下'
    if (ep.breaker_state === 'half-open') return '熔断冷却后试探恢复中'
    return '已上线 · E6 探测通过 · 熔断器 closed'
  }
  /** V00 卡 B 状态行：批次数 / 已回收厂商数 / 提案总数（遍历台账 vendors） */
  const offlineStats = computed(() => {
    const vendors = new Set<string>()
    let proposals = 0
    for (const run of deps.offlineRunList.value) {
      for (const [name, v] of Object.entries(run.vendors)) {
        vendors.add(name)
        proposals += v.n_proposals
      }
    }
    return { batches: deps.offlineRunList.value.length, vendors: vendors.size, proposals }
  })

  interface VendorRow {
    /** 端点 id（LTable row-key 用） */
    id: string
    ep: ProviderEndpointView
    /** ok 可评测 / warn 探测未过 / break 熔断中 / off 已下线 */
    status: 'ok' | 'warn' | 'break' | 'off'
    statusText: string
    tone: 'ok' | 'warn' | 'danger' | 'neutral'
    /** X07 屏内解释横幅正文 */
    explain: string
    latestReport: EvalReportSummary | null
  }
  /** V01 列表行；状态判定优先级：已下线 > 探测未过 > 熔断中 > 可评测 */
  const vendorRows = computed<VendorRow[]>(() =>
    deps.providers.value.map((ep) => {
      let status: VendorRow['status'] = 'ok'
      let statusText = '可评测'
      let tone: VendorRow['tone'] = 'ok'
      let explain = ''
      if (!ep.enabled) {
        status = 'off'
        statusText = '已下线'
        tone = 'neutral'
        explain = '端点已下线（enabled=false），评测不会调用它。到端点管理重新上线、E6 探测通过后即可评测。'
      } else if (!ep.gate_passed) {
        status = 'warn'
        statusText = '探测未过'
        tone = 'warn'
        explain =
          '端点已登记上线，但 E6 探测（样例句实调）未通过——实调会被门禁拦下，评测表单里该臂置灰。常见原因：鉴权失败（Key / appId 错）、端点不可达、响应字段路径与兼容层不符。'
      } else if (ep.breaker_state === 'open') {
        status = 'break'
        statusText = '熔断中'
        tone = 'danger'
        explain = '连续失败触发了熔断器，调用被暂时拦下。冷却结束或修好配置后会自动半开重试；急用可去端点管理核对配置。'
      }
      const latestReport = deps.reports.value.find((r) => r.arm === ep.arm_name) ?? null
      return { id: ep.id, ep, status, statusText, tone, explain, latestReport }
    }),
  )
  const vendorCols: LColumn<VendorRow>[] = [
    { key: 'arm', label: '厂商（臂名）' },
    { key: 'status', label: '状态', width: '150px' },
    { key: 'fingerprint', label: '配置指纹', width: '140px' },
    { key: 'latest', label: '最新报告', width: '140px' },
    { key: 'ops', label: '操作', width: '90px' },
  ]
  /** X07：屏内展开解释的端点 id（null = 收起；不做独立屏） */
  const blockedVendorId = ref<string | null>(null)
  const blockedRow = computed(() => vendorRows.value.find((r) => r.ep.id === blockedVendorId.value) ?? null)
  function showBlocked(ep: ProviderEndpointView) {
    blockedVendorId.value = ep.id
  }
  function dismissBlocked() {
    blockedVendorId.value = null
  }

  /** V04 场景注记 A：报告带端点实调摘要（只用 EvalReport.provider 现有字段，不发明成本/增量） */
  const providerReportNote = computed(() => {
    const p = deps.report.value?.provider
    if (!p) return null
    const latency: string[] = []
    if (p.latency_ms_p95 != null) latency.push(`延迟 p95 ${p.latency_ms_p95}ms`)
    if (p.latency_ms_p50 != null) latency.push(`p50 ${p.latency_ms_p50}ms`)
    return {
      identity: p.identity,
      armName: p.arm_name,
      latency: latency.length ? `本次实调：${latency.join(' · ')}。` : '',
    }
  })
  /** V04 场景注记 B：file:<vendor> 臂 → 从离线台账取该厂商回收质量 */
  const offlineReportNote = computed(() => {
    const arm = deps.report.value?.arm ?? ''
    if (!arm.startsWith('file:')) return null
    const vendor = arm.slice('file:'.length)
    for (const run of deps.offlineRunList.value) {
      const v = run.vendors[vendor]
      if (v) {
        return { vendor, n_proposals: v.n_proposals, downgraded: v.downgraded, unattributed: v.unattributed }
      }
    }
    return null
  })

  return {
    vendorEvaluable,
    vendorTagTitle,
    vendorEvaluableCount,
    offlineStats,
    vendorRows,
    vendorCols,
    blockedVendorId,
    blockedRow,
    showBlocked,
    dismissBlocked,
    providerReportNote,
    offlineReportNote,
  }
}
