/**
 * 服务总览（T2-3）：每行一个服务（类型 / 当前状态 / 最近测试结论），配置前先看全景。
 * 只读投影：输入全部是核心设置表单的开关 / 地址 ref + 测试结果表，自身无状态。
 */
import { computed, type Ref } from 'vue'
import type { LColumn } from '../ui'
import type { SettingsTestResult, SettingsTestTarget } from '../types'

interface OverviewRow {
  name: string
  kind: '进程内' | '外部服务' | '本地目录'
  state: string
  stateType: 'success' | 'info' | 'warning'
  test: SettingsTestResult | null
}

export function useServiceOverview(refs: {
  testResults: Ref<Partial<Record<SettingsTestTarget, SettingsTestResult>>>
  offlineMode: Ref<boolean>
  hanlpEndpoint: Ref<string>
  decisionEnabled: Ref<boolean>
  decisionEndpoint: Ref<string>
  l3Enabled: Ref<boolean>
  l3Endpoint: Ref<string>
  llmEnabled: Ref<boolean>
  embeddingEndpoint: Ref<string>
  tablesDir: Ref<string>
  lexiconsDir: Ref<string>
}) {
  const serviceColumns: LColumn<OverviewRow>[] = [
    { key: 'name', label: '服务', width: '150px' },
    { key: 'kind', label: '类型', width: '90px' },
    { key: 'state', label: '状态', width: '170px' },
    { key: 'test', label: '最近测试' },
  ]
  const stateTone = (t: OverviewRow['stateType']) =>
    t === 'success' ? ('ok' as const) : t === 'warning' ? ('warn' as const) : ('neutral' as const)

  const serviceOverview = computed<OverviewRow[]>(() => {
    const t = refs.testResults.value
    const row = (
      name: string,
      kind: OverviewRow['kind'],
      state: string,
      stateType: OverviewRow['stateType'],
      target?: SettingsTestTarget,
    ): OverviewRow => ({ name, kind, state, stateType, test: target ? (t[target] ?? null) : null })
    return [
      row('本地检查', '进程内', '始终可用', 'success'),
      row(
        '文本处理服务（HanLP）',
        '外部服务',
        refs.offlineMode.value ? '离线模式（仅本地）' : refs.hanlpEndpoint.value.trim() ? '已配置' : '未配置',
        refs.offlineMode.value ? 'info' : refs.hanlpEndpoint.value.trim() ? 'success' : 'warning',
        'hanlp',
      ),
      // 决策模型：zh v2 达标后重新列示（默认开启，#11.19 补五）
      row(
        '决策模型',
        '外部服务',
        refs.decisionEnabled.value
          ? refs.decisionEndpoint.value.trim()
            ? '已启用'
            : '已启用（未填地址）'
          : '未启用',
        refs.decisionEnabled.value ? 'success' : 'info',
        'decision',
      ),
      row(
        '快速定案（特征模型）',
        '外部服务',
        refs.l3Enabled.value
          ? refs.l3Endpoint.value.trim()
            ? '已启用'
            : '已启用（未填地址）'
          : '未启用',
        refs.l3Enabled.value ? 'success' : 'info',
        'l3',
      ),
      row('AI 复查（LLM）', '外部服务', refs.llmEnabled.value ? '已配置' : '未配置', refs.llmEnabled.value ? 'success' : 'warning', 'llm'),
      row(
        '知识查询（向量检索）',
        '外部服务',
        refs.embeddingEndpoint.value.trim() ? '已配置' : '未配置（知识查询停用）',
        refs.embeddingEndpoint.value.trim() ? 'success' : 'info',
        'embedding',
      ),
      row(
        '数据目录（表 / 词表）',
        '本地目录',
        refs.tablesDir.value.trim() && refs.lexiconsDir.value.trim() ? '已配置' : '未配置',
        refs.tablesDir.value.trim() && refs.lexiconsDir.value.trim() ? 'success' : 'warning',
        'tables_dir',
      ),
    ]
  })

  return { serviceColumns, stateTone, serviceOverview }
}
