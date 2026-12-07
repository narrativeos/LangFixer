import { describe, expect, it } from 'vitest'
import type { EvalLayerStats, EvalReport } from '../types'
import {
  armLabel,
  digest8,
  digestVerdictOf,
  jobStatusTone,
  jobStatusLabel,
  diffRowsOf,
  layerOnFlag,
  modeLabel,
  reportDigestLines,
  reportLabel,
  summaryVerdict,
} from './evalDisplay'
import type { EvalReportSummary } from '../types'

/** 全量 EvalReport 夹具：字段齐、数值可覆写（白话解读 / diff 断言用） */
function mkReport(overrides: Partial<EvalReport> = {}, statsOverrides: Partial<EvalLayerStats> = {}): EvalReport {
  const stats: EvalLayerStats = {
    n_pred: 100,
    tp_strict: 40,
    p_strict: 0.4,
    r_strict: 0.4,
    f_beta: 0.4,
    tp_overlap: 50,
    r_overlap: 0.5,
    fp_strict: 60,
    fp_overlap: 50,
    gate: { tp: 10, fp: 2, fn: 3, tn: 85, precision: 0.83, recall: 0.77, f1: 0.8 },
    recall_share: 0.4,
    attributed_gold: 40,
    ...statsOverrides,
  }
  const { recall_share: _s, attributed_gold: _a, ...overall } = stats
  return {
    id: 'r1',
    ts: '2026-12-01T00:00:00Z',
    benchmark: 'mucgec',
    split: 'dev',
    lang: 'zh',
    beta: 0.5,
    arm: 'current',
    mode: 'funnel',
    sentences: { total: 200, ok: 190, failed: 10 },
    n_sentences: 200,
    n_gold_sentences: 120,
    n_gold_edits: 250,
    overall,
    layers: { rule: stats, llm: stats },
    funnel: { llm_calls: 12, llm_calls_per_100: 6, llm_reach: 0.06, avg_llm_ms: 400, cumulative: [] },
    ...overrides,
  }
}

describe('臂 / 模式 / 层开关人话', () => {
  it('current 臂 → 当前设置；其余原样', () => {
    expect(armLabel('current')).toBe('当前设置')
    expect(armLabel('gpt-4o')).toBe('gpt-4o')
    expect(armLabel('file:midu')).toBe('file:midu')
  })
  it('模式：funnel / capability 翻译，未知原样', () => {
    expect(modeLabel('funnel')).toBe('漏斗模式')
    expect(modeLabel('capability')).toBe('能力模式')
    expect(modeLabel('x')).toBe('x')
  })
  it('层开关：undefined 不谎报为关', () => {
    expect(layerOnFlag()).toBe('未记录')
    expect(layerOnFlag(true)).toBe('开')
    expect(layerOnFlag(false)).toBe('关')
  })
})

describe('reportLabel', () => {
  it('基准取「（」前的短名，拼接子集 / 句数 / 臂 / 模式', () => {
    expect(reportLabel({ benchmark: 'mucgec', split: 'dev', arm: 'current', mode: 'funnel', n_sentences: 200 })).toBe(
      'MuCGEC / dev · 200 句 · 当前设置 · 漏斗模式',
    )
  })
  it('无子集 / 无句数：只拼基准与臂·模式；未知基准原样', () => {
    expect(reportLabel({ benchmark: 'cscd', arm: 'gpt-4o', mode: 'capability' })).toBe('CSCD · gpt-4o · 能力模式')
    expect(reportLabel({ benchmark: 'unknown-bm', arm: 'current', mode: 'funnel' })).toBe(
      'unknown-bm · 当前设置 · 漏斗模式',
    )
  })
})

describe('结论标签阈值', () => {
  it('0.8 / 0.5 分档；null 不评', () => {
    expect(digestVerdictOf(0.81)?.tone).toBe('ok')
    expect(digestVerdictOf(0.8)?.tone).toBe('ok')
    expect(digestVerdictOf(0.5)?.tone).toBe('warn')
    expect(digestVerdictOf(0.49)?.tone).toBe('danger')
    expect(digestVerdictOf(null)).toBeNull()
    expect(digestVerdictOf(undefined)).toBeNull()
  })
  it('summaryVerdict 与 digestVerdictOf 同一分档（历史列表 / 报告头共用）', () => {
    for (const v of [0.9, 0.8, 0.6, 0.5, 0.4, 0.1]) {
      expect(summaryVerdict({ r_strict: v } as EvalReportSummary)).toEqual(digestVerdictOf(v))
    }
  })
})

describe('reportDigestLines 白话解读', () => {
  it('null 报告 → 空行集', () => {
    expect(reportDigestLines(null)).toEqual([])
  })
  it('全量报告 → 三行：成绩 / 成本 / 功劳', () => {
    const lines = reportDigestLines(mkReport())
    expect(lines).toHaveLength(3)
    expect(lines[0]).toContain('用「MuCGEC」考了 200 句')
    expect(lines[0]).toContain('共有 250 处修改')
    expect(lines[1]).toContain('只有 6.0% 的句子最终惊动了大模型')
    expect(lines[1]).toContain('共 12 次调用')
    expect(lines[2]).toContain('功劳分配：')
  })
  it('无漏斗数据 → 少一行；无 FP 重叠 → 不提误报', () => {
    const noFunnel = mkReport({ funnel: undefined })
    expect(reportDigestLines(noFunnel)).toHaveLength(2)
    const clean = mkReport({}, { fp_overlap: 0 })
    expect(reportDigestLines(clean)[0]).not.toContain('误报')
  })
})

describe('diffRowsOf A/B 对比', () => {
  it('缺任一份 → 空表', () => {
    expect(diffRowsOf(null, mkReport())).toEqual([])
    expect(diffRowsOf(mkReport(), undefined)).toEqual([])
  })
  it('六行指标；delta = B − A', () => {
    const a = mkReport({ id: 'a' }, { f_beta: 0.4 })
    const b = mkReport({ id: 'b' }, { f_beta: 0.55 })
    const rows = diffRowsOf(a, b)
    expect(rows.map((r) => r.label)).toEqual([
      'Fβ（严格）',
      'P（严格）',
      'R（严格）',
      'R（重叠）',
      'FP（重叠）',
      '句级门控 F1',
    ])
    expect(rows[0]).toMatchObject({ a: 0.4, b: 0.55 })
    expect(Math.abs(rows[0]!.delta - 0.15)).toBeLessThan(1e-9)
  })
})

describe('digest8 / jobStatus 展示单元', () => {
  it('digest8 取 hex 段前 8 位；无前缀原样截', () => {
    expect(digest8('sha256:abcdef1234567890')).toBe('abcdef12')
    expect(digest8('abcdef1234567890')).toBe('abcdef12')
  })
  it('jobStatus：done/error 定调，其余进行中/排队', () => {
    expect(jobStatusTone('done')).toBe('ok')
    expect(jobStatusTone('error')).toBe('danger')
    expect(jobStatusTone('running')).toBe('warn')
    expect(jobStatusTone('pending')).toBe('warn')
    expect(jobStatusLabel('done')).toBe('完成')
    expect(jobStatusLabel('error')).toBe('失败')
    expect(jobStatusLabel('running')).toBe('运行中')
    expect(jobStatusLabel('pending')).toBe('排队中')
  })
})
