/**
 * 能力位（capability flags）：产品形态 = 共享核心工作区 + 三个扩展
 *
 * - learning     学习扩展：练习与复习、学习者画像入口
 * - proofreading 编校扩展：载体审校工作区、正误表导出
 * - ops          平台运营扩展：规则管理 / 知识维护 / 进化中心 / 测评中心 / 高级设置
 *
 * 能力位是**本地偏好**（localStorage），不是身份认证：
 * ops 位在 web 形态的解锁需 `POST /gec/ops/unlock` token 验证，
 * 真正的服务端防线在受 token 保护的写端点（决策表 / 知识库 / 数据集）。
 */
export interface Caps {
  learning: boolean
  proofreading: boolean
  ops: boolean
}

export const CAPS_KEY = 'langfixer.caps.v1'

/** 默认：核心工作区对所有人开放；学习场景默认开（核心用户），编校 / 运营默认关 */
export const DEFAULT_CAPS: Caps = { learning: true, proofreading: false, ops: false }

/** 纯函数清洗（可测）：非法值 / 缺字段回落默认 */
export function sanitizeCaps(raw: unknown): Caps {
  if (typeof raw !== 'object' || raw === null) return { ...DEFAULT_CAPS }
  const c = raw as Partial<Caps>
  return {
    learning: typeof c.learning === 'boolean' ? c.learning : DEFAULT_CAPS.learning,
    proofreading:
      typeof c.proofreading === 'boolean' ? c.proofreading : DEFAULT_CAPS.proofreading,
    ops: typeof c.ops === 'boolean' ? c.ops : DEFAULT_CAPS.ops,
  }
}

export function loadCaps(): Caps {
  try {
    const raw = localStorage.getItem(CAPS_KEY)
    if (!raw) return { ...DEFAULT_CAPS }
    return sanitizeCaps(JSON.parse(raw))
  } catch {
    // 隐私模式 / 非浏览器环境（node 测试）：静默回落默认
    return { ...DEFAULT_CAPS }
  }
}

export function saveCaps(caps: Caps): void {
  try {
    localStorage.setItem(CAPS_KEY, JSON.stringify(caps))
  } catch {
    /* 忽略 */
  }
}

/**
 * 用户手动拨过平台运营开关的记号：有它则不再自动置位（拨关是意图，跨刷新保持）；
 * 没有它且 whoami 为超管时自动开启（服务端鉴权已在，本地走过场只会制造摩擦）。
 */
const OPS_USER_CHOICE_KEY = 'langfixer.caps.ops.userChoice.v1'
export function markOpsUserChoice(): void {
  try {
    localStorage.setItem(OPS_USER_CHOICE_KEY, '1')
  } catch {
    /* 忽略 */
  }
}
export function hasOpsUserChoice(): boolean {
  try {
    return localStorage.getItem(OPS_USER_CHOICE_KEY) === '1'
  } catch {
    return false
  }
}

/** 非超管的 token 解锁是会话级的（sessionStorage）：换标签页/关窗即失效，
 * 不把运营台留在设备级偏好里——caps.ops 是 localStorage，超管开过之后
 * 同浏览器切普通账号会泄漏可见性；服务端只挡写不挡看，可见性得在前端钉住。 */
const OPS_SESSION_KEY = 'langfixer.ops.session.v1'
export function markOpsSessionUnlocked(): void {
  try {
    sessionStorage.setItem(OPS_SESSION_KEY, '1')
  } catch {
    /* 忽略 */
  }
}
export function hasOpsSessionUnlocked(): boolean {
  try {
    return sessionStorage.getItem(OPS_SESSION_KEY) === '1'
  } catch {
    return false
  }
}

/** 顶层视图（App.vue 与能力门控共用） */
export type AppView =
  | 'workspace'
  | 'docjobs'
  | 'learning'
  | 'media'
  | 'rules'
  | 'knowledge'
  | 'access'
  | 'evolution'
  | 'eval'
  | 'layers'
  | 'patrol'
  | 'settings'

/** 视图依赖的能力位（null = 共享核心视图，始终可见） */
export function viewCapKey(v: AppView): keyof Caps | null {
  if (v === 'learning') return 'learning'
  if (v === 'media') return 'proofreading'
  if (v === 'rules' || v === 'knowledge' || v === 'evolution' || v === 'eval' || v === 'patrol')
    return 'ops'
  // layers（各层贡献度报告）是只读质量透明面：评审密钥可达，故属核心视图
  return null
}

export function viewAllowed(v: AppView, caps: Caps): boolean {
  const key = viewCapKey(v)
  return key === null || caps[key]
}