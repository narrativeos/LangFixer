import { afterEach, describe, expect, it, vi } from 'vitest'
import { mergeIdentity, type Whoami } from './auth'

/**
 * 身份视图合成：这个对象此前是**逐字段手写字面量**重建的，于是后端每加一个可选字段
 * 都会在「登录后」那条路径上被静默丢掉（实测 `?token=` 直链登录后看不到密钥来源与指纹）。
 */
const anonymous: Whoami = {
  gateway: true,
  admin: false,
  token_id: null,
  authenticated: false,
  locked: true,
}

describe('mergeIdentity', () => {
  it('登录后保留密钥来源与指纹（手写字面量时丢的就是它俩）', () => {
    const me: Whoami = {
      ...anonymous,
      admin: true,
      authenticated: true,
      admin_token_source: 'env',
      admin_token_fp: '68f0f109',
    }
    expect(mergeIdentity(anonymous, me, { admin: true, token_id: null })).toEqual({
      gateway: true,
      admin: true,
      token_id: null,
      authenticated: true,
      locked: true,
      // 用户名账号视图：本次 whoami 未带 username → 按契约回 null（非旧字段丢失）
      username: null,
      admin_token_source: 'env',
      admin_token_fp: '68f0f109',
    })
  })

  it('换实例时不得留上一台的指纹：本次 whoami 没带就是没有', () => {
    const prev: Whoami = {
      ...anonymous,
      admin: true,
      authenticated: true,
      admin_token_source: 'generated',
      admin_token_fp: 'ffffffff',
    }
    const next = mergeIdentity(prev, { ...anonymous, locked: false })
    expect(next.admin_token_source).toBeUndefined()
    expect(next.admin_token_fp).toBeNull()
    expect(next.locked).toBe(false)
  })

  it('老服务端 whoami 失败（me = null）时登录仍算已验证，也不带密钥信息', () => {
    const next = mergeIdentity(anonymous, null, { admin: false, token_id: 'tok_9' })
    expect(next.authenticated).toBe(true)
    expect(next.admin).toBe(false)
    expect(next.token_id).toBe('tok_9')
    expect(next.gateway).toBe(true) // 回退到上一份快照
    expect(next.admin_token_fp).toBeNull()
  })

  it('未登录探测：身份字段以 whoami 为准', () => {
    const next = mergeIdentity(anonymous, { ...anonymous, gateway: false, locked: false })
    expect(next.gateway).toBe(false)
    expect(next.authenticated).toBe(false)
  })

  it('admin_initialized 透传：带 true / 带 false / 不带则 undefined（老服务端维持旧 UI）', () => {
    expect(mergeIdentity(anonymous, { ...anonymous, admin_initialized: true }).admin_initialized).toBe(
      true,
    )
    expect(mergeIdentity(anonymous, { ...anonymous, admin_initialized: false }).admin_initialized).toBe(
      false,
    )
    expect(mergeIdentity(anonymous, { ...anonymous }).admin_initialized).toBeUndefined()
    // 上一份快照带着 false，本次 whoami 不带：不得残留旧值（同指纹口径）
    const prev: Whoami = { ...anonymous, admin_initialized: false }
    expect(mergeIdentity(prev, { ...anonymous, admin_initialized: true }).admin_initialized).toBe(
      true,
    )
    expect(mergeIdentity(prev, { ...anonymous }).admin_initialized).toBeUndefined()
  })
})

/**
 * `?invite=` 直链：initGate 读入 inviteCode 并立即从地址栏剥掉（同 `?token=` 手法）。
 * 线上「点开邀请链接码没填上」就是这条解析没跑：App 靠 inviteCode 非空才优先展示
 * 邀请激活卡，解析丢了整页退回普通门禁。
 */
describe('initGate 邀请码直链解析', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    vi.resetModules()
  })

  it('?invite= 进 inviteCode 并从地址栏剥掉，其余参数保留', async () => {
    const replaceState = vi.fn()
    vi.stubGlobal('window', {
      location: {
        search: '?invite=lfi_demo1&other=1',
        href: 'https://x.test/?invite=lfi_demo1&other=1',
      },
      history: { replaceState },
      addEventListener: () => {},
    })
    vi.doMock('../api/client', () => ({
      isTauri: false,
      api: {
        whoami: async () => ({
          gateway: false,
          admin: false,
          token_id: null,
          authenticated: false,
          locked: true,
        }),
      },
    }))
    const { initGate, inviteCode } = await import('./auth')
    await initGate()
    expect(inviteCode.value).toBe('lfi_demo1')
    const url = String(replaceState.mock.calls[0]?.[2])
    expect(url).not.toContain('invite=')
    expect(url).toContain('other=1')
  })

  it('没有 invite / token 参数：不碰地址栏，inviteCode 保持 null', async () => {
    const replaceState = vi.fn()
    vi.stubGlobal('window', {
      location: { search: '?other=1', href: 'https://x.test/?other=1' },
      history: { replaceState },
      addEventListener: () => {},
    })
    vi.doMock('../api/client', () => ({
      isTauri: false,
      api: {
        whoami: async () => ({
          gateway: false,
          admin: false,
          token_id: null,
          authenticated: false,
          locked: true,
        }),
      },
    }))
    const { initGate, inviteCode } = await import('./auth')
    await initGate()
    expect(inviteCode.value).toBeNull()
    expect(replaceState).not.toHaveBeenCalled()
  })
})
