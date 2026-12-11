/**
 * 测评默认参数单一来源：测评中心「发起评测」表单初值 /「一键默认评测」+
 * 进化中心「贡献与轮次」一键贡献测量的兜底参数；口径与 eval_server.py 默认一致。
 */
export const EVAL_DEFAULTS = {
  benchmark: 'mucgec',
  split: null as string | null,
  arm: 'current',
  /** 默认漏斗模式（自然级联）：贴近真实使用路径；能力模式（强制 LLM）用于测层级能力上限 */
  mode: 'funnel' as const,
  subset: 200,
  seed: 42,
  workers: 8,
}