/**
 * API 域：身份与门禁——whoami / 登录三路径 / 管理面（令牌 / 用户 / 邀请）
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import { http, inTauri } from './transport'


/** 验证机制身份视图（GET /auth/whoami）：门禁页与面板收口都读它 */
export interface Whoami {
  /** 网关形态（`LANGFIXER_GATEWAY=1`）；单机形态 false */
  gateway: boolean
  /** 超管（超管密钥或其会话） */
  admin: boolean
  /** 当前评审令牌 id（超管 / 未登录为 null） */
  token_id: string | null
  /** 凭证已验证：false 时产品界面不展示（先过门禁页） */
  authenticated: boolean
  /** 产品界面是否需要验证：网关形态恒真；单机形态看登录门是否开启（默认开启） */
  locked: boolean
  /** 服务端接受用户名密码登录（内建 admin 账号）；门禁页据此展示账号表单 */
  password_login?: boolean
  /** 超管密钥来源：`env` = `LANGFIXER_ADMIN_TOKEN` 持有；`generated` = 安装时生成落 gw_meta。
   *  仅对已验证的超管回（匿名探测不带此字段），桌面端 invoke 亦不带 */
  admin_token_source?: 'env' | 'generated'
  /** 当前超管密钥指纹（SHA-256 前 8 位 hex），用于核对「这台实例活的是哪把」，非密钥本身 */
  admin_token_fp?: string | null
  /** 当前密钥的用户名账号（已创建时）；超管 / 未设口令为 null 或缺省 */
  username?: string | null
  /** 口令是管理面临时口令，登录后应立即修改 */
  must_change?: boolean
  /** 管理员账号是否已初始化：false = 从未设置过管理员密码（首启走初始化表单）；
   *  老服务端不带此字段 = undefined，维持旧登录 UI */
  admin_initialized?: boolean
}

export const authApi = {
  // ── 验证机制：token 门禁 / 免注册会话 / 管理面密钥 ──────────────────────
  /** GET /auth/whoami — 身份探测（未登录也回 200，供门禁页判断，不抛 401）；
   *  桌面端 invoke 不走 HTTP、无门禁，恒为已验证超管 */
  whoami(): Promise<Whoami> {
    if (inTauri)
      return Promise.resolve({
        gateway: false,
        admin: true,
        token_id: null,
        authenticated: true,
        locked: false,
      })
    return http.get<Whoami>('/auth/whoami').then((r) => r.data)
  },

  /** POST /auth/session — 一枚密钥（评审或超管）换短时效会话 cookie（body `{"token":...}`） */
  login(token: string): Promise<{ token_id: string | null; label: string; admin: boolean; must_change?: boolean }> {
    if (inTauri) return Promise.reject(new Error('桌面端无需登录'))
    return http.post('/auth/session', { token }).then((r) => r.data)
  },

  /** POST /auth/session — 用户名密码登录（超管账号或密钥的用户名账号） */
  loginPassword(
    username: string,
    password: string,
  ): Promise<{ token_id: string | null; label: string; admin: boolean; must_change?: boolean }> {
    if (inTauri) return Promise.reject(new Error('桌面端无需登录'))
    return http.post('/auth/session', { username, password }).then((r) => r.data)
  },

  /** POST /auth/admin/init — 首次启动初始化管理员账号：用超管激活密钥认领本机并设置 admin 密码，
   *  成功即拿到 admin 会话（Set-Cookie）。401 激活密钥无效 / 400 口令不合要求 /
   *  409 {error:"already_initialized"} / 429 频率限制 */
  initAdmin(b: {
    token: string
    password: string
    username?: string
  }): Promise<{ ok: boolean; username: string }> {
    if (inTauri) return Promise.reject(new Error('桌面端无此体系'))
    return http.post('/auth/admin/init', b).then((r) => r.data)
  },

  /** POST /auth/invite/activate — 公开端点：一次性邀请码激活新账号并建立会话；
   *  409 error: invite_invalid | invite_expired | invite_used | username_taken */
  activateInvite(
    code: string,
    username: string,
    password: string,
  ): Promise<{ ok: boolean; username: string; token_id: string | null }> {
    if (inTauri) return Promise.reject(new Error('桌面端无此体系'))
    return http.post('/auth/invite/activate', { code, username, password }).then((r) => r.data)
  },

  /** POST /auth/credentials — 当前密钥身份自服务：首次设口令（给 username）或改口令（给 oldPassword） */
  setCredentials(
    newPassword: string,
    opts: { username?: string; oldPassword?: string },
  ): Promise<{ ok: boolean; username: string; must_change: boolean }> {
    if (inTauri) return Promise.reject(new Error('桌面端无此体系'))
    return http
      .post('/auth/credentials', {
        new_password: newPassword,
        username: opts.username,
        old_password: opts.oldPassword,
      })
      .then((r) => r.data)
  },

  /** POST /auth/password — 改管理员密码（需已验证的管理员登录态） */
  changePassword(oldPassword: string, newPassword: string): Promise<{ ok: boolean }> {
    if (inTauri) return Promise.reject(new Error('桌面端无密码体系'))
    return http.post('/auth/password', { old_password: oldPassword, new_password: newPassword }).then((r) => r.data)
  },

  /** POST /auth/logout — 结束当前会话（服务端即刻失效） */
  logout(): Promise<void> {
    if (inTauri) return Promise.resolve()
    return http.post('/auth/logout').then(() => undefined)
  },

  /** GET /admin/tokens — 密钥清单 + 用量（仅超管；明文不回）。
   *  用量取自日账 `gw_usage`：`used_retained` 是**保留期内**累计（旧账由清理任务删除） */
  adminTokens(): Promise<
    {
      id: string
      label: string
      quota_chars: number
      revoked: boolean
      used_today: number
      used_retained: number
      days_used: number
      last_day: number | null
      /** 调用级日志口径（含被拒请求）；老服务端无此字段 */
      calls_today?: number
      calls_retained?: number
    }[]
  > {
    return http
      .get<{
        tokens: {
          id: string
          label: string
          quota_chars: number
          revoked: boolean
          used_today: number
          used_retained: number
          days_used: number
          last_day: number | null
          calls_today?: number
          calls_retained?: number
        }[];
      }>('/admin/tokens')
      .then((r) => r.data.tokens)
  },

  /** GET /admin/stats — 概览：密钥数 / 在途会话 / 用量与调用合计 / 保留天数 */
  adminStats(): Promise<{
    tokens_total: number
    tokens_active: number
    active_sessions: number
    chars_today: number
    chars_retained: number
    calls_today?: number
    calls_retained?: number
    retention_days: number
  }> {
    return http
      .get<{
        tokens_total: number
        tokens_active: number
        active_sessions: number
        chars_today: number
        chars_retained: number
        calls_today?: number
        calls_retained?: number
        retention_days: number
      }>('/admin/stats')
      .then((r) => r.data)
  },

  /** POST /admin/tokens — 签发一枚评审密钥（明文只在这一次响应里出现）；
   *  可同时创建用户名账号，代生成的临时口令也只回这一次 */
  adminIssueToken(
    label: string,
    quotaChars: number,
    user?: { username: string; password?: string },
  ): Promise<{ id: string; token: string; username?: string; password?: string }> {
    return http
      .post<{ id: string; token: string; username?: string; password?: string }>('/admin/tokens', {
        label,
        quota_chars: quotaChars,
        username: user?.username,
        password: user?.password,
      })
      .then((r) => r.data)
  },

  /** GET /admin/users — 用户名账号清单（仅超管） */
  adminUsers(): Promise<
    { username: string; token_id: string; must_change: boolean; revoked: boolean; created_at: number }[]
  > {
    return http
      .get<{
        users: { username: string; token_id: string; must_change: boolean; revoked: boolean; created_at: number }[]
      }>('/admin/users')
      .then((r) => r.data.users)
  },

  /** POST /admin/users — 为已签发的密钥创建用户名账号；缺省口令时服务端生成临时口令（只回这一次） */
  adminCreateUser(
    tokenId: string,
    username: string,
    password?: string,
  ): Promise<{ username: string; token_id: string; password?: string }> {
    return http
      .post<{ username: string; token_id: string; password?: string }>('/admin/users', {
        token_id: tokenId,
        username,
        password,
      })
      .then((r) => r.data)
  },

  /** POST /admin/users/:username/reset — 重置口令（临时口令只回一次；在途会话作废） */
  adminResetUser(username: string, password?: string): Promise<{ ok: boolean; password?: string }> {
    return http
      .post<{ ok: boolean; password?: string }>(`/admin/users/${encodeURIComponent(username)}/reset`, {
        password,
      })
      .then((r) => r.data)
  },

  /** DELETE /admin/users/:username — 删口令别名（密钥本身保留，MCP 仍可用） */
  adminDeleteUser(username: string): Promise<void> {
    return http.delete(`/admin/users/${encodeURIComponent(username)}`).then(() => undefined)
  },

  /** POST /admin/tokens/:id/revoke — 吊销（在途会话即刻失效） */
  adminRevokeToken(id: string): Promise<void> {
    return http
      .post(`/admin/tokens/${encodeURIComponent(id)}/revoke`)
      .then(() => undefined)
  },

  /** POST /admin/invites — 生成一次性邀请码（仅超管）；code 明文只在这一次响应里出现。
   *  ttl_hours 缺省 72；quota_chars 缺省不限 */
  adminCreateInvite(
    label?: string,
    quotaChars?: number,
    ttlHours?: number,
  ): Promise<{ id: string; code: string; label: string; quota_chars: number; expires_at: number }> {
    return http
      .post<{
        id: string
        code: string
        label: string
        quota_chars: number
        expires_at: number
      }>('/admin/invites', {
        label,
        quota_chars: quotaChars,
        ttl_hours: ttlHours,
      })
      .then((r) => r.data)
  },

  /** GET /admin/invites — 邀请码清单（仅超管；code 不回）。expires_at/created_at 为 unix 秒 */
  adminListInvites(): Promise<
    {
      id: string
      label: string
      quota_chars: number
      created_at: number
      expires_at: number
      used_at: number | null
      used_by: string | null
    }[]
  > {
    return http
      .get<{
        invites: {
          id: string
          label: string
          quota_chars: number
          created_at: number
          expires_at: number
          used_at: number | null
          used_by: string | null
        }[]
      }>('/admin/invites')
      .then((r) => r.data.invites)
  },

  /** DELETE /admin/invites/:id — 撤销未用邀请码 */
  adminDeleteInvite(id: string): Promise<void> {
    return http.delete(`/admin/invites/${encodeURIComponent(id)}`).then(() => undefined)
  },


}
