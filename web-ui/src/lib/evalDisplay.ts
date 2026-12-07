/**
 * 测评中心的「白话化」展示逻辑：基准 / 层名 / 臂名 / 报告标签 / 白话解读 / A/B diff。
 * 纯函数、零状态：组件只包一层 computed 调用这里；行级断言见 evalDisplay.test.ts。
 * 从 EvaluationCenter.vue 拆出（文件超 2000 行时的展示层下沉）。
 */
import { pct } from './format'
import type { EvalReport, EvalReportSummary } from '../types'

/** 评测基准注册表（id ↔ 展示名 / 可用子集） */
export const BENCHMARKS = [
  { id: 'mucgec', name: 'MuCGEC（zh · F0.5）', splits: ['dev'] },
  { id: 'cscd', name: 'CSCD（zh · F1）', splits: ['cscd', 'sig15', 'med', 'law'] },
  { id: 'nacgec', name: 'NaCGEC（zh · F0.5）', splits: ['nacgec'] },
  // CTCDataset 原生（母语者）集：真实流量代理与泛化性；datasets/prepare_ctc.py
  { id: 'cscdns', name: 'CSCD-NS 原生微博（zh · F1）', splits: ['cscdns'] },
  { id: 'nlpcc23', name: 'NLPCC2023 task8（zh · F1）', splits: ['nlpcc23'] },
  { id: 'sig13', name: 'SIGHAN-2013 修订（zh · F1）', splits: ['sig13'] },
  { id: 'sig14', name: 'SIGHAN-2014 修订（zh · F1）', splits: ['sig14'] },
  { id: 'cctc', name: 'CCTC 跨句（zh · F0.5）', splits: ['cctc'] },
  { id: 'midu', name: '蜜度 2022 真实场景（zh · F0.5）', splits: ['midu'] },
  { id: 'miduf', name: '蜜度 2022 决赛（zh · F0.5）', splits: ['miduf'] },
  { id: 'ctc21', name: 'CTC2021 校对集（zh · F0.5）', splits: ['ctc21'] },
  { id: 'jfleg', name: 'JFLEG（en · F0.5）', splits: ['dev', 'test'] },
]

export const LAYER_ORDER = ['rule', 'decision', 'knowledge', 'feature', 'statistical', 'llm']
export const LAYER_NAMES: Record<string, string> = {
  rule: '① 规则',
  decision: '② 决策',
  knowledge: '②.5 知识',
  feature: '③-F L3',
  statistical: '③-S 统计',
  llm: '③ LLM',
}

/** 臂人话名：'current' → 当前设置；其余（模型 id / file:<vendor>）原样 */
export function armLabel(arm: string): string {
  return arm === 'current' ? '当前设置' : arm
}
export function modeLabel(mode: string): string {
  return mode === 'funnel' ? '漏斗模式' : mode === 'capability' ? '能力模式' : mode
}
/** 层开关人话：缺失/未记录 → 「未记录」，不谎报为关 */
export function layerOnFlag(v?: boolean): string {
  return v == null ? '未记录' : v ? '开' : '关'
}
/** 人话报告标签：基准名/子集 · 句数 · 臂 · 模式——历史列表 / 对比下拉 / 报告标题统一使用 */
export function reportLabel(
  r: { benchmark: string; split?: string | null; arm: string; mode: string; n_sentences?: number },
): string {
  const bm = BENCHMARKS.find((b) => b.id === r.benchmark)
  const bench = bm ? bm.name.split('（')[0] : r.benchmark
  const sp = r.split ? ` / ${r.split}` : ''
  const n = r.n_sentences != null ? ` · ${r.n_sentences} 句` : ''
  return `${bench}${sp}${n} · ${armLabel(r.arm)} · ${modeLabel(r.mode)}`
}

/** 结论标签：按「一字不差改对率」粗分（仅口头参考；正式结论看 Fβ 趋势与 A/B 对比） */
export function digestVerdictOf(
  rStrict: number | null | undefined,
): { tone: 'ok' | 'warn' | 'danger'; text: string } | null {
  if (rStrict == null) return null
  if (rStrict >= 0.8) return { tone: 'ok', text: '整体不错' }
  if (rStrict >= 0.5) return { tone: 'warn', text: '还有提升空间' }
  return { tone: 'danger', text: '需要重点调优' }
}

/** 历史列表行的结论标签：与报告头 digestVerdictOf 同一分档（字段名不同而已） */
export function summaryVerdict(r: EvalReportSummary): { tone: 'ok' | 'warn' | 'danger'; text: string } | null {
  return digestVerdictOf(r.r_strict)
}

/** 白话报告解读：由报告数据生成三行——总体成绩 / LLM 成本 / 层级功劳；只陈事实不发明阈值 */
export function reportDigestLines(r: EvalReport | null): string[] {
  if (!r) return []
  const lines: string[] = []
  const o = r.overall
  const bm = BENCHMARKS.find((b) => b.id === r.benchmark)
  const bench = bm ? bm.name.split('（')[0] : r.benchmark
  if (o.r_strict != null && o.p_strict != null) {
    let s = `用「${bench}」考了 ${r.n_sentences} 句，标准答案里共有 ${r.n_gold_edits} 处修改。`
    s += `系统把其中 ${pct(o.r_strict)} 改到与标准答案一字不差；`
    s += `系统改出的内容里 ${pct(o.p_strict)} 是真修改`
    if (o.fp_overlap) s += `，另有 ${o.fp_overlap} 处「标准答案没错却多改了」的误报`
    lines.push(s + '。')
  }
  if (r.funnel) {
    let s = `成本视角：只有 ${pct(r.funnel.llm_reach)} 的句子最终惊动了大模型`
    if (r.funnel.llm_calls != null) s += `（共 ${r.funnel.llm_calls} 次调用）`
    s += '；其余句子靠规则 / 知识层就地解决，几乎零成本。'
    lines.push(s)
  }
  const contribs = LAYER_ORDER.flatMap((k) => {
    const st = r.layers[k]
    return st && st.recall_share > 0 ? [{ name: LAYER_NAMES[k] ?? k, share: st.recall_share }] : []
  })
    .sort((a, b) => b.share - a.share)
    .slice(0, 3)
  if (contribs.length) {
    lines.push(
      `功劳分配：${contribs.map((c) => `${c.name} ${pct(c.share)}`).join('、')}——份额 = 该层「最先改对」的修改占比，排前的是主力。`,
    )
  }
  return lines
}

/** A/B 对比差异行（B 相对 A 的 delta；缺任一份报告为空表） */
export function diffRowsOf(
  a: EvalReport | null | undefined,
  b: EvalReport | null | undefined,
): { label: string; a: number; b: number; delta: number }[] {
  if (!a || !b) return []
  const av = a.overall
  const bv = b.overall
  const num = (v: unknown) => (typeof v === 'number' ? v : 0)
  return [
    { label: 'Fβ（严格）', a: num(av.f_beta), b: num(bv.f_beta), delta: num(bv.f_beta) - num(av.f_beta) },
    { label: 'P（严格）', a: num(av.p_strict), b: num(bv.p_strict), delta: num(bv.p_strict) - num(av.p_strict) },
    { label: 'R（严格）', a: num(av.r_strict), b: num(bv.r_strict), delta: num(bv.r_strict) - num(av.r_strict) },
    { label: 'R（重叠）', a: num(av.r_overlap), b: num(bv.r_overlap), delta: num(bv.r_overlap) - num(av.r_overlap) },
    { label: 'FP（重叠）', a: num(av.fp_overlap), b: num(bv.fp_overlap), delta: num(bv.fp_overlap) - num(av.fp_overlap) },
    {
      label: '句级门控 F1',
      a: num(av.gate?.f1),
      b: num(bv.gate?.f1),
      delta: num(bv.gate?.f1) - num(av.gate?.f1),
    },
  ]
}
