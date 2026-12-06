import axios from 'axios'
import type {
  AdoptResult,
  AnalyzedError,
  AnalyzeResult,
  AppSettings,
  ApplyReport,
  AttributionResult,
  CategoryInfo,
  ChannelRunResponse,
  CustomWord,
  DecisionTableMeta,
  DecisionTableView,
  DetectResponse,
  DetectTimings,
  DetectProgress,
  DocChunkRow,
  DocJobCreated,
  DocJobDetail,
  DocJobListItem,
  DocJobProgress,
  DocJobResults,
  ErrorItem,
  ExampleList,
  ExplainResponse,
  FeedbackHistory,
  FeedbackResponse,
  HistoryDetail,
  HistoryListItem,
  HistoryListPage,
  IngestDraftItem,
  IngestSessionDetail,
  IngestSessionSummary,
  IngestStartResponse,
  KnowledgePoint,
  KnowledgeSource,
  L3FlywheelStatus,
  MergePlan,
  PackCleanResponse,
  PackExportResult,
  PackImportResponse,
  PackSummary,
  ParsedDocPreview,
  ProbeResponse,
  ProviderChannelSettings,
  ProviderEndpointView,
  ProviderUpsertRequest,
  ProvidersView,
  L3RetrainResult,
  LanguageInfo,
  LearnedKnowledge,
  LearningStats,
  ListWordsResponse,
  LlmExplainStreamHandlers,
  PutTogglesResponse,
  RecallTestResult,
  ReflectLlmResult,
  RuleInfo,
  RulePlan,
  RulesResponse,
  SettingsTestResult,
  DepStatus,
  DepsSnapshot,
  SettingsTestTarget,
  SessionAnalysis,
  SessionMeta,
  SessionRecord,
  Mistake,
  TableVersion,
  ToggleResponse,
  UpdateSettingsBody,
  ValidateResponse,
  EvalRunRequest,
  EvalJob,
  EvalCompareResponse,
  EvalLayersResponse,
  EvalReport,
  EvalReportSummary,
  OfflineExportResult,
  OfflineIngestResult,
  OfflineRun,
  ReflectRunRequest,
  ReflectRunResponse,
  ReflectionReportSummary,
  ReflectionReportFull,
  ReflectionSuggestionRow,
  ReviewRating,
  TrainingJobRow,
  TrainPoolResponse,
  TrainLlmDataResponse,
  TrainL3RetrainResponse,
  TrainLexiconApplyResponse,
  TrainRunSuggestionResponse,
  ContributionResponse,
  OptimizationRound,
  RoundEvaluateResponse,
  RoundReport,
  MediaApplyMode,
  MediaInspectResult,
  MediaJob,
  MediaMode,
  MediaProbes,
  MediaReportBody,
  MediaReportResult,
  ObservabilityAlerts,
  ObservabilityDayRow,
  ObservabilitySourcesResponse,
} from '../types'

const http = axios.create({ baseURL: '/', timeout: 60000 })

/** 业务端点回 401 + login_required（登录门 / 会话失效）：广播回门禁事件。
 *  whoami 设计上匿名也回 200，不经过这里。 */
http.interceptors.response.use(
  (r) => r,
  (e: unknown) => {
    const resp = (e as {
      response?: { status?: number; data?: { login_required?: boolean; message?: string; error?: string } }
    })?.response
    if (
      resp?.status === 401 &&
      resp.data?.login_required &&
      typeof window !== 'undefined'
    ) {
      window.dispatchEvent(new Event('langfixer:locked'))
    }
    // ApiError 体带中文 message（次选 error）：换进 e.message，errMsg(e) 不再
    // 露出「Request failed with status code NNN」这类英文 axios 默认文案
    const cnMsg = resp?.data?.message ?? resp?.data?.error
    if (cnMsg && e instanceof Error) e.message = cnMsg
    return Promise.reject(e)
  },
)

/** ApiError 体是 `{ error: 人话原因 }`；axios 自带 message 只有状态码，
 *  换成服务端原文供 errMsg 展示（同 llmRecheck 口径；如删除 409 的引用清单） */
function rethrowApiError(e: unknown): never {
  const body = (e as { response?: { data?: { error?: string } } })?.response?.data
  if (body?.error) throw new Error(body.error)
  throw e
}

/** responseType: 'blob' 时错误响应体也是 Blob → 读回文本还原为常规 Error（保留服务端错误消息） */
async function normalizeBlobError(e: unknown): Promise<unknown> {
  const data = (e as { response?: { data?: unknown } })?.response?.data
  if (data instanceof Blob) {
    try {
      const text = await data.text()
      const parsed = JSON.parse(text) as { error?: string }
      return new Error(parsed.error ?? text)
    } catch {
      /* 非 JSON 错误体：保持原错误 */
    }
  }
  return e
}

/** 浏览器端导出 zip：请求 ?format=zip 附件并触发浏览器下载 */
async function exportZipDownload(sourceId: string): Promise<PackExportResult> {
  try {
    const resp = await http.post(
      `/gec/knowledge/dataset/${encodeURIComponent(sourceId)}/export`,
      null,
      { params: { format: 'zip' }, responseType: 'blob' },
    )
    const blob = resp.data as Blob
    const disposition = String(resp.headers?.['content-disposition'] ?? '')
    const match = disposition.match(/filename="?([^";]+)"?/)
    const filename = match?.[1] ?? `${sourceId}-resource-pack.zip`
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    a.click()
    URL.revokeObjectURL(url)
    return { filename, size_bytes: blob.size }
  } catch (e) {
    throw await normalizeBlobError(e)
  }
}

/** 载体（图片 / PDF / Word）审校两端都可用：链路在 `media-flow` crate 里只有一份——
 *  Web 端打 api-server 的 HTTP，桌面端 invoke `desktop-app/src/media.rs` 的同一套编排
 *  （注入的是本地检测级联）。字节传输差异由下面两个 helper 抹平：`invoke` 只能走 JSON */
interface BinaryPayload {
  content_type: string
  data_b64: string
  size_bytes?: number
}

/** Uint8Array → base64（分块：整图几 MB，直接 spread 会爆调用栈） */
function bytesToB64(data: Uint8Array): string {
  let bin = ''
  const chunk = 0x8000
  for (let i = 0; i < data.length; i += chunk) {
    bin += String.fromCharCode(...data.subarray(i, i + chunk))
  }
  return btoa(bin)
}

/** `{ content_type, data_b64 }` → Blob（预览图 / 导出产物） */
function b64ToBlob(p: BinaryPayload): Blob {
  const bin = atob(p.data_b64)
  const bytes = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
  return new Blob([bytes], { type: p.content_type || 'application/octet-stream' })
}

/** Tauri 桌面端内部 invoke（window.__TAURI_INTERNALS__，无需 @tauri-apps/api 依赖）
 *  桌面端离线运行：检测/归因/决策表/讲解全部走 Rust 侧命令，不依赖 api-server */
type TauriInternals = {
  invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>
  transformCallback?: (cb: (resp: { error?: string; payload?: unknown }) => void, once?: boolean) => number
  removeCallback?: (id: number) => void
}
const tauri = (
  typeof window !== 'undefined' ? (window as unknown as { __TAURI_INTERNALS__?: TauriInternals }) : undefined
)?.__TAURI_INTERNALS__
const inTauri = !!tauri
/** 是否运行在 Tauri 桌面端（前端自适应布局 / 面板分支用；store 据此选进度事件通道：事件订阅 vs 轮询） */
export const isTauri = inTauri

/** 订阅 Tauri 事件（原生菜单栏 menu-action / 窗口拖放 tauri://drag-drop）。
 *  Web 形态（无 Tauri）为 no-op，返回空解绑函数。 */
export function tauriListen(event: string, handler: (payload: unknown) => void): () => void {
  const internals = tauri
  if (!internals?.transformCallback) return () => {}
  const cbId = internals.transformCallback((resp) => handler(resp.payload), false)
  let eventId: number | undefined
  void internals
    .invoke('plugin:event|listen', { event, target: { kind: 'any' }, handler: cbId })
    .then((id) => {
      eventId = id as number
    })
    .catch(() => {
      /* 事件插件不可用：静默（菜单/拖放功能自然失效，不影响主流程） */
    })
  return () => {
    if (eventId !== undefined) void internals.invoke('plugin:event|unlisten', { event, eventId }).catch(() => {})
    internals.removeCallback?.(cbId)
  }
}

/** Tauri 命令参数（与 desktop-app/src/commands.rs 的 Rust 参数名一一对应，snake_case） */
interface ExplainBody {
  lang: string
  error_type: string
  attribution?: string
  cefr?: string
  session_id?: string
  session_error_count?: number
  target_language?: string
}

/** 桌面端 LLM 讲解：invoke('explain') 返回 JSON 字符串；LLM 未配置时 resolve(null)（与 Web 端 502 语义一致） */
async function tauriExplain(body: ExplainBody): Promise<ExplainResponse | null> {
  try {
    const raw = await tauri!.invoke('explain', {
      lang: body.lang,
      errorType: body.error_type,
      attribution: body.attribution ?? null,
      cefr: body.cefr ?? null,
      sessionId: body.session_id ?? null,
      sessionErrorCount: body.session_error_count ?? null,
      targetLanguage: body.target_language ?? null,
    })
    return JSON.parse(raw as string) as ExplainResponse
  } catch (e) {
    const msg = typeof e === 'string' ? e : (e as Error)?.message ?? String(e)
    // 桌面端 explain 未配置 LLM 时报错含「未配置」→ 回退静态建议
    if (msg.includes('未配置')) return null
    throw new Error(msg)
  }
}

/** 桌面端历史详情 → 列表项（与 Web 端 /gec/history 列表结构一致） */
function toHistoryListItem(h: HistoryDetail): HistoryListItem {
  let errorCount = 0
  try {
    errorCount = (JSON.parse(h.errors_json) as unknown[]).length
  } catch {
    /* 忽略无法解析的 errors_json */
  }
  let totalMs: number | null = null
  if (h.timings_json) {
    try {
      totalMs = (JSON.parse(h.timings_json) as DetectTimings).total_ms ?? null
    } catch {
      /* 忽略无法解析的 timings_json */
    }
  }
  return {
    id: h.id,
    session_id: h.session_id,
    lang: h.lang,
    text_preview: Array.from(h.text).slice(0, 80).join(''),
    error_count: errorCount,
    total_ms: totalMs,
    version: h.version ?? null,
    created_at: h.created_at,
  }
}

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

export const api = {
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


  listLanguages(): Promise<LanguageInfo[]> {
    if (inTauri) return tauri!.invoke('languages').then((r) => r as LanguageInfo[])
    return http.get<LanguageInfo[]>('/gec/languages').then((r) => r.data)
  },

  /** POST /gec/detect（桌面端：invoke detect）；支持可选 category 过滤 + 漏报强制兜底（forceLlm）
   *  + 忽略缓存重检（refresh：跳过服务端 LRU / 历史复用，强制实检）；
   *  Web 端支持 signal 取消；level>=2 或 forceLlm 时超时放宽到 180s（LLM 兜底常超 60s） */
  detect(
    lang: string,
    text: string,
    category?: string,
    level?: number,
    forceLlm?: boolean,
    opts?: { signal?: AbortSignal; progressId?: string; refresh?: boolean },
  ): Promise<DetectResponse> {
    if (inTauri)
      return tauri!
        .invoke('detect', {
          lang,
          text,
          category: category ?? null,
          level: level ?? null,
          forceLlm: forceLlm ?? false,
          refresh: opts?.refresh ?? false,
          progressId: opts?.progressId ?? null,
        })
        .then((r) => r as DetectResponse)
    const url = category ? `/gec/detect?category=${encodeURIComponent(category)}` : '/gec/detect'
    return http
      .post<DetectResponse>(
        url,
        {
          lang,
          text,
          level: level ?? 1,
          force_llm: forceLlm ?? false,
          ...(opts?.refresh ? { refresh: true } : {}),
        },
        {
          signal: opts?.signal,
          timeout: forceLlm || (level ?? 1) >= 2 ? 180_000 : 60_000,
          ...(opts?.progressId ? { headers: { 'X-Progress-Id': opts.progressId } } : {}),
        },
      )
      .then((r) => r.data)
  },

  /** GET /gec/detect/progress?id= —— 检测阶段事件快照（仅 Web；桌面端经 detect:stage 事件直达）。
   *  found=false 表示后端尚未登记（POST 刚发出）或条目已回收，继续轮询即可 */
  detectProgress(id: string): Promise<DetectProgress> {
    return http
      .get<DetectProgress>('/gec/detect/progress', { params: { id }, timeout: 5_000 })
      .then((r) => r.data)
  },

  /** GET /gec/rules?lang= — 列出指定语言的所有规则（桌面端：invoke list_rules） */
  listRules(lang: string): Promise<RulesResponse> {
    if (inTauri) return tauri!.invoke('list_rules', { lang }).then((r) => r as RulesResponse)
    return http.get<RulesResponse>('/gec/rules', { params: { lang } }).then((r) => r.data)
  },

  /** GET /gec/knowledge/sources — 知识源注册表（桌面端：invoke knowledge_sources） */
  listKnowledgeSources(): Promise<KnowledgeSource[]> {
    if (inTauri) return tauri!.invoke('knowledge_sources').then((r) => r as KnowledgeSource[])
    return http.get<KnowledgeSource[]>('/gec/knowledge/sources').then((r) => r.data)
  },

  /** GET /gec/knowledge/points?lang=&source_id= — 知识点列表（可按知识源过滤；
   *  桌面端：invoke knowledge_points） */
  listKnowledgePoints(lang: string, sourceId?: string): Promise<KnowledgePoint[]> {
    if (inTauri)
      return tauri!
        .invoke('knowledge_points', { lang, sourceId: sourceId ?? null })
        .then((r) => r as KnowledgePoint[])
    return http
      .get<KnowledgePoint[]>('/gec/knowledge/points', {
        params: { lang, ...(sourceId ? { source_id: sourceId } : {}) },
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest — 一键导入：注册知识源 + 正文分块 + 后台逐块 agent 挖掘
   *  （桌面端：invoke start_ingest） */
  startIngest(body: {
    source_id: string
    title: string
    author?: string
    edition?: string
    lang: string
    license_scope?: string
    text: string
  }): Promise<IngestStartResponse> {
    if (inTauri)
      return tauri!.invoke('start_ingest', { req: body }).then((r) => r as IngestStartResponse)
    return http.post<IngestStartResponse>('/gec/knowledge/ingest', body).then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest — 导入会话摘要列表（桌面端：invoke ingest_sessions） */
  listIngestSessions(): Promise<IngestSessionSummary[]> {
    if (inTauri) return tauri!.invoke('ingest_sessions').then((r) => r as IngestSessionSummary[])
    return http.get<IngestSessionSummary[]>('/gec/knowledge/ingest').then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest/:id — 会话详情（进度/草稿/错误/状态；桌面端：invoke ingest_session） */
  getIngestSession(sourceId: string): Promise<IngestSessionDetail> {
    if (inTauri)
      return tauri!.invoke('ingest_session', { sourceId }).then((r) => r as IngestSessionDetail)
    return http.get<IngestSessionDetail>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}`).then(
      (r) => r.data,
    )
  },

  /** GET /gec/knowledge/ingest/:id/drafts — 草稿明细（含逐条归并预判；桌面端：invoke ingest_drafts） */
  listIngestDrafts(sourceId: string): Promise<IngestDraftItem[]> {
    if (inTauri) return tauri!.invoke('ingest_drafts', { sourceId }).then((r) => r as IngestDraftItem[])
    return http
      .get<IngestDraftItem[]>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/drafts`)
      .then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest/:id/plan — 发布预览（归并计划；桌面端：invoke ingest_plan） */
  getIngestPlan(sourceId: string): Promise<MergePlan> {
    if (inTauri) return tauri!.invoke('ingest_plan', { sourceId }).then((r) => r as MergePlan)
    return http
      .get<MergePlan>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/plan`)
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest/:id/publish — 人工一键发布（热更新知识库；
   *  服务器设置 GEC_TABLES_UPDATE_TOKEN 时需 token；桌面端：invoke publish_ingest） */
  publishIngest(sourceId: string, token?: string): Promise<ApplyReport> {
    if (inTauri)
      return tauri!.invoke('publish_ingest', { sourceId }).then((r) => r as ApplyReport)
    return http
      .post<ApplyReport>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/publish`, null, {
        headers: token ? { 'X-Tables-Update-Token': token } : undefined,
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest/:id/discard — 放弃会话（丢弃草稿；桌面端：invoke discard_ingest） */
  discardIngest(sourceId: string): Promise<{ source_id: string; dropped_drafts: number }> {
    if (inTauri)
      return tauri!
        .invoke('discard_ingest', { sourceId })
        .then((r) => r as { source_id: string; dropped_drafts: number })
    return http
      .post<{ source_id: string; dropped_drafts: number }>(
        `/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/discard`,
      )
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/parse-preview — 书本文件解析预览（不落状态；
   *  桌面端：invoke parse_preview） */
  parsePreview(filename: string, data: Uint8Array): Promise<ParsedDocPreview> {
    if (inTauri)
      return tauri!
        .invoke('parse_preview', { filename, data: Array.from(data) })
        .then((r) => r as ParsedDocPreview)
    return http
      .post<ParsedDocPreview>('/gec/knowledge/parse-preview', data, {
        params: { filename },
        headers: { 'Content-Type': 'application/octet-stream' },
      })
      .then((r) => r.data)
  },

  /** 文件上传导入：解析 + 章节选择 + 分块 + 后台逐块挖掘
   *  （桌面端：invoke start_ingest_file） */
  startIngestFile(body: {
    filename: string
    data: Uint8Array
    source_id: string
    title?: string
    author?: string
    edition?: string
    lang: string
    license_scope?: string
    chapters?: number[]
  }): Promise<IngestStartResponse> {
    if (inTauri)
      return tauri!
        .invoke('start_ingest_file', {
          req: { ...body, data: Array.from(body.data) },
        })
        .then((r) => r as IngestStartResponse)
    return http
      .post<IngestStartResponse>('/gec/knowledge/ingest/upload', body.data, {
        params: {
          filename: body.filename,
          source_id: body.source_id,
          title: body.title ?? '',
          author: body.author ?? '',
          edition: body.edition ?? '',
          lang: body.lang,
          license_scope: body.license_scope ?? 'internal_test',
          ...(body.chapters && body.chapters.length ? { chapters: body.chapters.join(',') } : {}),
        },
        headers: { 'Content-Type': 'application/octet-stream' },
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest/:id/derive-rules — 开启归因规则派生
   *  （知识点挖掘完成后、发布前；桌面端：invoke derive_rules） */
  deriveIngestRules(sourceId: string): Promise<{ source_id: string; batches_total: number }> {
    if (inTauri)
      return tauri!
        .invoke('derive_rules', { sourceId })
        .then((r) => r as { source_id: string; batches_total: number })
    return http
      .post<{ source_id: string; batches_total: number }>(
        `/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/derive-rules`,
      )
      .then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest/:id/rules-plan — 规则归并预览（null = 无规则草稿；
   *  桌面端：invoke ingest_rules_plan） */
  getIngestRulesPlan(sourceId: string): Promise<RulePlan | null> {
    if (inTauri) return tauri!.invoke('ingest_rules_plan', { sourceId }).then((r) => r as RulePlan | null)
    return http
      .get<RulePlan | null>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/rules-plan`)
      .then((r) => r.data)
  },

  /** GET /gec/knowledge/dataset/:id — 资源包盘点（点数/规则数/aux/草稿清单；
   *  删除前预览；桌面端：invoke dataset_summary） */
  datasetSummary(sourceId: string): Promise<PackSummary> {
    if (inTauri) return tauri!.invoke('dataset_summary', { sourceId }).then((r) => r as PackSummary)
    return http
      .get<PackSummary>(`/gec/knowledge/dataset/${encodeURIComponent(sourceId)}`)
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/dataset/:id/export?format=zip — 打包导出为 zip 压缩包：
   *  浏览器端直接触发下载（文件名 {source_id}-resource-pack.zip）；
   *  桌面端先弹原生「另存为」选择保存位置（dialog 插件），取消返回 null */
  async exportDataset(sourceId: string): Promise<PackExportResult | null> {
    if (inTauri) {
      const target = (await tauri!
        .invoke('plugin:dialog|save', {
          options: {
            title: '导出资源包（zip 压缩包）',
            defaultPath: `${sourceId}-resource-pack.zip`,
            filters: [{ name: '资源包压缩包', extensions: ['zip'] }],
          },
        })
        .catch(() => null)) as string | null
      if (!target) return null
      return (await tauri!.invoke('dataset_export', {
        sourceId,
        path: target,
      })) as PackExportResult
    }
    return exportZipDownload(sourceId)
  },

  /** 删除前自动备份：不弹「另存为」——桌面端写默认导出目录（同名自动加时间戳），
   *  浏览器端直接下载；失败由调用方中止删除 */
  async exportDatasetBackup(sourceId: string): Promise<PackExportResult> {
    if (inTauri)
      return (await tauri!.invoke('dataset_export', { sourceId })) as PackExportResult
    return exportZipDownload(sourceId)
  },

  /** POST /gec/knowledge/dataset/import — 导入资源包（请求体 = zip 压缩包或裸
   *  资源包 JSON 字节；校验通过后知识库热更新 + 决策表按 _meta 合并 + 决策数据
   *  写回；服务器设置 token 时需携带；桌面端：invoke dataset_import_bytes） */
  importDataset(data: Uint8Array, token?: string): Promise<PackImportResponse> {
    if (inTauri)
      return tauri!
        .invoke('dataset_import_bytes', { data: Array.from(data) })
        .then((r) => r as PackImportResponse)
    return http
      .post<PackImportResponse>('/gec/knowledge/dataset/import', data, {
        headers: {
          'Content-Type': 'application/octet-stream',
          ...(token ? { 'X-Tables-Update-Token': token } : {}),
        },
        transformRequest: (d) => d,
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/dataset/:id/clean — 删除资源包（知识库 + 决策表该源规则行 +
   *  决策数据 + 草稿；keepOrphanPoints=true 保留失去全部背书的点；
   *  桌面端：invoke dataset_clean） */
  cleanDataset(
    sourceId: string,
    keepOrphanPoints?: boolean,
    token?: string,
  ): Promise<PackCleanResponse> {
    if (inTauri)
      return tauri!
        .invoke('dataset_clean', { sourceId, keepOrphanPoints: keepOrphanPoints ?? false })
        .then((r) => r as PackCleanResponse)
    return http
      .post<PackCleanResponse>(
        `/gec/knowledge/dataset/${encodeURIComponent(sourceId)}/clean`,
        null,
        {
          params: keepOrphanPoints ? { keep_orphan_points: '1' } : undefined,
          headers: token ? { 'X-Tables-Update-Token': token } : undefined,
        },
      )
      .then((r) => r.data)
  },

  /** PUT /gec/rules/:id/toggle — 切换规则开关（桌面端：invoke toggle_rule） */
  toggleRule(lang: string, id: string, enabled: boolean): Promise<ToggleResponse> {
    if (inTauri)
      return tauri!.invoke('toggle_rule', { lang, id, enabled }).then((r) => r as ToggleResponse)
    return http
      .put<ToggleResponse>(`/gec/rules/${encodeURIComponent(id)}/toggle`, null, {
        params: { lang, enabled },
      })
      .then((r) => r.data)
  },

  /** POST /gec/custom-words — 添加自定义词（桌面端：invoke add_custom_word） */
  addCustomWord(lang: string, word: string, reason?: string): Promise<CustomWord> {
    if (inTauri)
      return tauri!
        .invoke('add_custom_word', { lang, word, reason: reason ?? null })
        .then((r) => r as CustomWord)
    return http
      .post<CustomWord>('/gec/custom-words', { lang, word, reason: reason ?? '' })
      .then((r) => r.data)
  },

  /** GET /gec/custom-words?lang= — 列出自定义词（桌面端：invoke list_custom_words） */
  listCustomWords(lang: string): Promise<ListWordsResponse> {
    if (inTauri)
      return tauri!
        .invoke('list_custom_words', { lang })
        .then((r) => ({ lang, words: r as CustomWord[] }))
    return http.get<ListWordsResponse>('/gec/custom-words', { params: { lang } }).then((r) => r.data)
  },

  /** DELETE /gec/custom-words/:id — 删除自定义词（桌面端：invoke remove_custom_word） */
  removeCustomWord(id: number): Promise<void> {
    if (inTauri) return tauri!.invoke('remove_custom_word', { id }).then(() => undefined)
    return http.delete(`/gec/custom-words/${id}`).then(() => undefined)
  },

  /** POST /gec/llm-feedback — LLM 兜底结果反馈（采纳/拒绝）（桌面端：invoke llm_feedback）
   *  采纳返回 `AdoptResult`（`via: 'rule'` 规则分支 / `via: 'knowledge'` 知识分支）；
   *  拒绝返回 `{ action: 'reject', message, word_id? }` */
  llmFeedback(
    lang: string,
    error: ErrorItem,
    action: 'adopt' | 'reject',
  ): Promise<AdoptResult | { action: 'reject'; message: string; word_id?: number }> {
    if (inTauri)
      return tauri!
        .invoke('llm_feedback', { lang, error, action })
        .then((r) => r as AdoptResult | { action: 'reject'; message: string; word_id?: number })
    return http
      .post<AdoptResult | { action: 'reject'; message: string; word_id?: number }>('/gec/llm-feedback', {
        lang,
        error,
        action,
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/recall-test — 知识召回测试（桌面端：invoke test_knowledge_recall）
   *  给定全文与候选知识，判定 ②.5 知识召回层是否命中；未配置嵌入服务时 would_hit = null */
  testKnowledgeRecall(
    lang: string,
    text: string,
    candidate: { text: string; error_type: string; correction: string },
  ): Promise<RecallTestResult> {
    if (inTauri)
      return tauri!
        .invoke('test_knowledge_recall', { lang, text, candidate })
        .then((r) => r as RecallTestResult)
    return http
      .post<RecallTestResult>('/gec/knowledge/recall-test', { lang, text, candidate })
      .then((r) => r.data)
  },

  /**
   * GET /gec/history — 分页列出检测历史（桌面端：invoke list_history，同构 { items, total, offset, limit }）
   * q = 全文关键词（服务端字面子串匹配）；offset = 页偏移
   */
  listHistory(params?: {
    session_id?: string
    lang?: string
    limit?: number
    offset?: number
    q?: string
  }): Promise<HistoryListPage> {
    if (inTauri)
      return tauri!
        .invoke('list_history', {
          sessionId: params?.session_id ?? null,
          lang: params?.lang ?? null,
          limit: params?.limit ?? null,
          offset: params?.offset ?? null,
          q: params?.q ?? null,
        })
        .then((r) => {
          const p = r as { items: HistoryDetail[]; total: number; offset: number; limit: number }
          return {
            items: p.items.map(toHistoryListItem),
            total: p.total,
            offset: p.offset,
            limit: p.limit,
          }
        })
    return http.get<HistoryListPage>('/gec/history', { params }).then((r) => r.data)
  },

  /** GET /gec/history/:id — 查看单条详情（桌面端：invoke get_history） */
  getHistory(id: number): Promise<HistoryDetail> {
    if (inTauri) return tauri!.invoke('get_history', { id }).then((r) => r as HistoryDetail)
    return http.get<HistoryDetail>(`/gec/history/${id}`).then((r) => r.data)
  },

  /** DELETE /gec/history/:id — 删除单条（桌面端：invoke remove_history） */
  removeHistory(id: number): Promise<void> {
    if (inTauri) return tauri!.invoke('remove_history', { id }).then(() => undefined)
    return http.delete(`/gec/history/${id}`).then(() => undefined)
  },

  /** DELETE /gec/history — 清空全部（桌面端：invoke clear_history） */
  clearHistory(): Promise<{ deleted: number }> {
    if (inTauri) return tauri!.invoke('clear_history').then((n) => ({ deleted: n as number }))
    return http.delete<{ deleted: number }>('/gec/history').then((r) => r.data)
  },

  /** POST /gec/attribute */
  attribute(body: {
    lang: string
    error_type: string
    confidence: number
    session_error_count: number
    session_meta?: SessionMeta | null
  }): Promise<AttributionResult> {
    return http.post<AttributionResult>('/gec/attribute', body).then((r) => r.data)
  },

  /** POST /gec/analyze — 检测 + 归因一站式（桌面端：invoke analyze）；level 为三级响应级别（1/2/3，缺省 1）；
   *  Web 端支持 signal 取消；level>=2 时超时放宽到 180s */
  analyze(
    lang: string,
    text: string,
    sessionId?: string,
    level?: number,
    opts?: { signal?: AbortSignal; progressId?: string },
  ): Promise<AnalyzeResult> {
    if (inTauri)
      return tauri!
        .invoke('analyze', {
          lang,
          text,
          sessionId: sessionId ?? null,
          level: level ?? null,
          forceLlm: false,
          progressId: opts?.progressId ?? null,
        })
        .then((r) => r as AnalyzeResult)
    return http
      .post<AnalyzeResult>(
        '/gec/analyze',
        {
          lang,
          text,
          session_id: sessionId ?? null,
          level: level ?? 1,
        },
        {
          signal: opts?.signal,
          timeout: (level ?? 1) >= 2 ? 180_000 : 60_000,
          ...(opts?.progressId ? { headers: { 'X-Progress-Id': opts.progressId } } : {}),
        },
      )
      .then((r) => r.data)
  },

  /** GET /gec/tables（桌面端：invoke list_tables） */
  listTables(): Promise<DecisionTableMeta[]> {
    if (inTauri) return tauri!.invoke('list_tables').then((r) => r as DecisionTableMeta[])
    return http.get<DecisionTableMeta[]>('/gec/tables').then((r) => r.data)
  },

  /** GET /gec/tables/:lang（桌面端：invoke get_table，仅返回原始 JDM JSON） */
  getTable(lang: string): Promise<DecisionTableView> {
    if (inTauri)
      return tauri!.invoke('get_table', { lang }).then((r) => ({
        meta: { lang, version: '', updated_at: '' },
        raw: r as string,
      }))
    return http.get<DecisionTableView>(`/gec/tables/${lang}`).then((r) => r.data)
  },

  /** PUT /gec/tables/:lang — 热更新（原始 JDM JSON 字符串；桌面端：invoke update_table） */
  putTable(lang: string, raw: string): Promise<DecisionTableMeta> {
    if (inTauri) return tauri!.invoke('update_table', { lang, tableJson: raw }).then((r) => r as DecisionTableMeta)
    return http
      .put<DecisionTableMeta>(`/gec/tables/${lang}`, raw, {
        headers: { 'Content-Type': 'application/json' },
        transformRequest: [(data: unknown) => data],
      })
      .then((r) => r.data)
  },

  /** POST /gec/tables/:lang/validate — dry-run 校验（不替换当前表，返回具体错误） */
  validateTable(lang: string, raw: string): Promise<ValidateResponse> {
    return http
      .post<ValidateResponse>(`/gec/tables/${lang}/validate`, raw, {
        headers: { 'Content-Type': 'application/json' },
        transformRequest: [(data: unknown) => data],
      })
      .then((r) => r.data)
  },

  /** POST /gec/tables/:lang/try — 用给定上下文对当前内存表试算（改行 → 试算 → 确认） */
  tryTable(
    lang: string,
    ctx: {
      error_type: string
      confidence?: number
      session_error_count?: number
      grammar_point?: string | null
    },
  ): Promise<AttributionResult> {
    return http
      .post<AttributionResult>(`/gec/tables/${lang}/try`, {
        lang,
        error_type: ctx.error_type,
        confidence: ctx.confidence ?? 0.9,
        session_error_count: ctx.session_error_count ?? 0,
        session_meta: null,
        grammar_point: ctx.grammar_point ?? null,
      })
      .then((r) => r.data)
  },

  /** GET /gec/tables/:lang/versions — 版本历史（新 → 旧） */
  listTableVersions(lang: string, limit = 50): Promise<TableVersion[]> {
    return http
      .get<TableVersion[]>(`/gec/tables/${lang}/versions`, { params: { limit } })
      .then((r) => r.data)
  },

  /** POST /gec/tables/:lang/rollback — 回滚到指定版本（重新走校验 + 原子替换） */
  rollbackTable(lang: string, version: number): Promise<DecisionTableMeta> {
    return http
      .post<DecisionTableMeta>(`/gec/tables/${lang}/rollback`, { version })
      .then((r) => r.data)
  },

  /** PUT /gec/rules/:lang/toggles — 批量设置规则开关（持久化，重启不丢；桌面端：invoke put_toggles） */
  putRuleToggles(lang: string, toggles: Record<string, boolean>): Promise<PutTogglesResponse> {
    if (inTauri)
      return tauri!.invoke('put_toggles', { lang, toggles }).then((r) => r as PutTogglesResponse)
    return http
      .put<PutTogglesResponse>(`/gec/rules/${lang}/toggles`, { toggles })
      .then((r) => r.data)
  },

  /** GET /gec/rules/:id/examples — 规则示例对分页列表（桌面端：invoke list_rule_examples） */
  listRuleExamples(
    lang: string,
    id: string,
    page = 1,
    pageSize = 50,
  ): Promise<ExampleList> {
    if (inTauri)
      return tauri!
        .invoke('list_rule_examples', { lang, id, page, pageSize })
        .then((r) => r as ExampleList)
    return http
      .get<ExampleList>(`/gec/rules/${encodeURIComponent(id)}/examples`, {
        params: { lang, page, page_size: pageSize },
      })
      .then((r) => r.data)
  },

  /** POST /gec/sessions — 创建会话 */
  createSession(body: { lang: string; upstream_id?: string }): Promise<SessionMeta> {
    return http.post<SessionMeta>('/gec/sessions', body).then((r) => r.data)
  },

  /** GET /gec/sessions/:id — 获取会话详情（桌面端：invoke('get_session')，不存在时按 lang 建档） */
  getSession(id: string, lang = 'zh'): Promise<SessionRecord> {
    if (inTauri)
      return tauri!.invoke('get_session', { sessionId: id, lang }).then((r) => r as SessionRecord)
    return http.get<SessionRecord>(`/gec/sessions/${id}`).then((r) => r.data)
  },

  /** PUT /gec/sessions/:id/profile — 更新学习者画像（母语 / 自评 CEFR；部分更新）
   *  桌面端：invoke('update_session_profile')（同构） */
  updateSessionProfile(
    id: string,
    body: { lang?: string; native_language?: string; cefr?: string },
  ): Promise<SessionRecord> {
    const lang = body.lang ?? 'zh'
    if (inTauri)
      return tauri!
        .invoke('update_session_profile', {
          sessionId: id,
          lang,
          nativeLanguage: body.native_language ?? null,
          cefr: body.cefr ?? null,
        })
        .then((r) => r as SessionRecord)
    return http.put<SessionRecord>(`/gec/sessions/${id}/profile`, body).then((r) => r.data)
  },

  /** GET /gec/sessions/:id/mistakes — 错题本列表（Phase 2 学习扩展）
   *  桌面端：invoke('session_mistakes')（同构） */
  listSessionMistakes(id: string): Promise<Mistake[]> {
    if (inTauri)
      return tauri!.invoke('session_mistakes', { sessionId: id }).then((r) => r as Mistake[])
    return http.get<Mistake[]>(`/gec/sessions/${id}/mistakes`).then((r) => r.data)
  },

  /** GET /gec/sessions/:id/review — 到期复习队列（Phase 2 间隔复习）
   *  桌面端：invoke('session_review_queue')（同构） */
  listReviewQueue(id: string): Promise<Mistake[]> {
    if (inTauri)
      return tauri!.invoke('session_review_queue', { sessionId: id }).then((r) => r as Mistake[])
    return http.get<Mistake[]>(`/gec/sessions/${id}/review`).then((r) => r.data)
  },

  /** POST /gec/sessions/:id/mistakes/:mid/review — 记录一次复习结果
   *  （FSRS 四键：again/hard/good/easy → 间隔按记忆状态与评分个性化递增，到期 ≥30 天已掌握）
   *  桌面端：invoke('review_mistake')（同构） */
  reviewMistake(id: string, mistakeId: number, rating: ReviewRating): Promise<{ ok: boolean }> {
    if (inTauri)
      return tauri!
        .invoke('review_mistake', { sessionId: id, mistakeId, rating })
        .then(() => ({ ok: true }))
    return http
      .post<{ ok: boolean }>(`/gec/sessions/${id}/mistakes/${mistakeId}/review`, { rating })
      .then((r) => r.data)
  },

  /** POST /gec/sessions/:id/mistakes/:mid/review/undo — 撤销最近一次复习
   *  （还原复习前记忆状态；每卡仅一次，5s 时间窗由 UI 侧把关）
   *  桌面端：invoke('undo_review_mistake')（同构） */
  undoReviewMistake(id: string, mistakeId: number): Promise<{ ok: boolean }> {
    if (inTauri)
      return tauri!
        .invoke('undo_review_mistake', { sessionId: id, mistakeId })
        .then(() => ({ ok: true }))
    return http
      .post<{ ok: boolean }>(`/gec/sessions/${id}/mistakes/${mistakeId}/review/undo`)
      .then((r) => r.data)
  },

  /** POST /gec/ops/unlock — 「平台运营」角色解锁验证（web 形态；配置了
   *  GEC_TABLES_UPDATE_TOKEN 时需匹配 token，否则 401）。桌面端本地单用户直接放行 */
  opsUnlock(token?: string): Promise<{ unlocked: boolean }> {
    if (inTauri) return Promise.resolve({ unlocked: true })
    return http
      .post<{ unlocked: boolean }>(
        '/gec/ops/unlock',
        {},
        token ? { headers: { 'X-Tables-Update-Token': token } } : undefined,
      )
      .then((r) => r.data)
  },

  /** PUT /gec/sessions/:id/archive — 归档 */
  archiveSession(id: string): Promise<{ session_id: string; status: string }> {
    return http.put<{ session_id: string; status: string }>(`/gec/sessions/${id}/archive`).then((r) => r.data)
  },

  /** PUT /gec/sessions/:id/restore — 恢复 */
  restoreSession(id: string): Promise<{ session_id: string; status: string }> {
    return http.put<{ session_id: string; status: string }>(`/gec/sessions/${id}/restore`).then((r) => r.data)
  },

  /** DELETE /gec/sessions/:id — 删除会话（级联删除历史；桌面端：invoke delete_session）
   *  错题移除、复习进度保留（全局记忆 global_mastery 不随会话删除） */
  deleteSession(id: string): Promise<{ deleted: boolean; session_id: string }> {
    if (inTauri)
      return tauri!
        .invoke('delete_session', { sessionId: id })
        .then(() => ({ deleted: true, session_id: id }))
    return http.delete<{ deleted: boolean; session_id: string }>(`/gec/sessions/${id}`).then((r) => r.data)
  },

  /** GET /gec/sessions/:id/analysis — 会话统一错误画像（错题本 + 习惯性错误同一投影） */
  getSessionAnalysis(id: string): Promise<SessionAnalysis> {
    if (inTauri)
      return tauri!.invoke('session_analysis', { sessionId: id }).then(
        (r) => r as SessionAnalysis,
      )
    return http.get<SessionAnalysis>(`/gec/sessions/${id}/analysis`).then((r) => r.data)
  },

  /** GET /gec/mistakes — 全局错题本（跨会话聚合；sessions_seen = 出现会话数）
   *  桌面端：invoke('global_mistakes')（同构） */
  listGlobalMistakes(): Promise<Mistake[]> {
    if (inTauri) return tauri!.invoke('global_mistakes').then((r) => r as Mistake[])
    return http.get<Mistake[]>('/gec/mistakes').then((r) => r.data)
  },

  /** GET /gec/review — 全局到期复习队列（跨会话；已掌握不进入）
   *  桌面端：invoke('global_review_queue')（同构） */
  listGlobalReviewQueue(): Promise<Mistake[]> {
    if (inTauri) return tauri!.invoke('global_review_queue').then((r) => r as Mistake[])
    return http.get<Mistake[]>('/gec/review').then((r) => r.data)
  },

  /** POST /gec/mistakes/:gid/review — 全局错题复习结果
   *  （FSRS 四键调度挂在错题键上：跨会话共享，删会话不丢，同一错误重现记忆复活）
   *  桌面端：invoke('review_global_mistake')（同构） */
  reviewGlobalMistake(gid: number, rating: ReviewRating): Promise<{ ok: boolean }> {
    if (inTauri)
      return tauri!.invoke('review_global_mistake', { gid, rating }).then(() => ({ ok: true }))
    return http.post<{ ok: boolean }>(`/gec/mistakes/${gid}/review`, { rating }).then((r) => r.data)
  },

  /** POST /gec/mistakes/:gid/review/undo — 撤销全局错题最近一次复习
   *  桌面端：invoke('undo_global_review')（同构） */
  undoGlobalReview(gid: number): Promise<{ ok: boolean }> {
    if (inTauri) return tauri!.invoke('undo_global_review', { gid }).then(() => ({ ok: true }))
    return http.post<{ ok: boolean }>(`/gec/mistakes/${gid}/review/undo`).then((r) => r.data)
  },

  /** GET /gec/stats — 学习统计（D1）：近 N 天逐日采纳/复习计数 + 评分分布 + 全时累计
   *  桌面端：invoke('global_stats')（同构） */
  getLearningStats(days = 30): Promise<LearningStats> {
    if (inTauri) return tauri!.invoke('global_stats', { days }).then((r) => r as LearningStats)
    return http.get<LearningStats>(`/gec/stats?days=${days}`).then((r) => r.data)
  },

  /** GET /gec/analysis — 全局统一错误画像（确认错误基准，跨会话，含掌握度摘要）
   *  桌面端：invoke('global_analysis')（同构） */
  getGlobalAnalysis(): Promise<SessionAnalysis> {
    if (inTauri) return tauri!.invoke('global_analysis').then((r) => r as SessionAnalysis)
    return http.get<SessionAnalysis>('/gec/analysis').then((r) => r.data)
  },

  /** GET /gec/settings — 运行时设置（HanLP 地址 + 离线开关 + 目录配置 + LLM 参数 + LLM 请求模式）
   *  桌面端：invoke('get_settings')（设置文件 > 环境变量 > 内置默认，桌面端默认离线） */
  getSettings(): Promise<AppSettings> {
    if (inTauri) return tauri!.invoke('get_settings').then((r) => r as AppSettings)
    return http.get<AppSettings>('/gec/settings').then((r) => r.data)
  },

  /** PUT /gec/settings — 更新运行时设置（部分更新：仅提供要修改的字段；即时生效 + 持久化）
   *  桌面端：invoke('update_settings')（同上，持久化到本地设置文件） */
  updateSettings(body: UpdateSettingsBody): Promise<AppSettings> {
    if (inTauri) return tauri!.invoke('update_settings', { body }).then((r) => r as AppSettings)
    return http.put<AppSettings>('/gec/settings', body).then((r) => r.data)
  },

  /** POST /gec/settings/test — 测试指定配置项的服务连通性 / 可用性（只读探测，不修改配置）
   *  桌面端：invoke('test_setting')（同构）
   *  target: hanlp / llm / decision / l3 / embedding / tables_dir / lexicons_dir / all */
  testSetting(target: SettingsTestTarget): Promise<SettingsTestResult> {
    if (inTauri) return tauri!.invoke('test_setting', { target }).then((r) => r as SettingsTestResult)
    // 服务不可达时后端按配置的超时返回失败结果（非 HTTP 错误）；axios 超时放宽到 90s 兜底
    return http
      .post<SettingsTestResult>('/gec/settings/test', { target }, { timeout: 90000 })
      .then((r) => r.data)
  },

  /** GET /gec/deps — 依赖服务状态快照（服务端启动自检 + 主动拉起结果）；
   *  桌面端引擎进程内运行、无独立依赖服务，回退空快照 */
  listDeps(): Promise<DepsSnapshot> {
    if (inTauri)
      return Promise.resolve({ updated_at: '', items: [] } as DepsSnapshot)
    return http.get<DepsSnapshot>('/gec/deps').then((r) => r.data)
  },

  /** POST /gec/deps/start — 拉起单个本机可管依赖（decision / l3 / char_gate）；
   *  侧车加载 torch 模型可达分钟级，超时放宽到 10 分钟 */
  startDep(id: string): Promise<DepStatus> {
    return http
      .post<DepStatus>('/gec/deps/start', { id }, { timeout: 600000 })
      .then((r) => r.data)
  },

  /** POST /gec/deps/recheck — 重新探测（可指定单项 id；不拉起、不改配置） */
  recheckDeps(id?: string): Promise<DepsSnapshot> {
    return http.post<DepsSnapshot>('/gec/deps/recheck', { id: id ?? null }).then((r) => r.data)
  },

  /** POST /gec/explain — LLM 个性化讲解
   *  未配置 LLM_API_KEY 时服务端返回 503，此处 resolve(null)，调用方回退静态建议；
   *  桌面端走 invoke('explain')（未配置 LLM 时同样 resolve(null)） */
  async explain(body: {
    lang: string
    error_type: string
    attribution?: string
    cefr?: string
    session_id?: string
    session_error_count?: number
    target_language?: string
  }): Promise<ExplainResponse | null> {
    if (inTauri) return tauriExplain(body)
    try {
      const r = await http.post<ExplainResponse>('/gec/explain', body)
      return r.data
    } catch (e) {
      // 服务端 ApiError::ServiceUnavailable → 503（LLM 未配置）
      if (axios.isAxiosError(e) && e.response?.status === 503) return null
      throw e
    }
  },

  /** POST /gec/recheck — 对全文中某一句做定向 LLM 复查（「待复查」条目的 LLM 复查按钮）。
   *  span 为该句在 text 中的字节区间（与 ErrorItem.span 同语义）。
   *  失败（未配置 / 网关报错）抛错并携带服务端原因，由调用方展示并可重试；
   *  桌面端走 invoke('recheck')，参数名 camelCase，返回 JSON 字符串。 */
  async llmRecheck(
    lang: string,
    text: string,
    span: [number, number],
  ): Promise<ErrorItem[]> {
    if (inTauri) {
      const raw = await tauri!.invoke('recheck', { lang, text, span })
      return JSON.parse(raw as string) as ErrorItem[]
    }
    try {
      const r = await http.post<{ errors: ErrorItem[] }>(
        '/gec/recheck',
        { lang, text, span },
        { timeout: 120000 },
      )
      return r.data.errors
    } catch (e) {
      // 服务端 ApiError 体是 { error: 人话原因 }；axios 自带的 message 只有状态码，
      // 换成 body 里的原因供 store 展示（如「AI 复查未配置…」）
      const body = (e as { response?: { data?: { error?: string } } })?.response?.data
      if (body?.error) throw new Error(body.error)
      throw e
    }
  },

  /** POST /gec/explain/stream — LLM 个性化讲解（SSE，逐 token 回调）；未配置时回退静态建议。
   *  桌面端无 SSE 通道：回退为非流式 explain，一次性投递 meta + 全文 */
  async explainStream(
    body: {
      lang: string
      error_type: string
      attribution?: string
      cefr?: string
      session_id?: string
      target_language?: string
    },
    handlers: LlmExplainStreamHandlers,
  ): Promise<boolean | null> {
    if (inTauri) {
      const res = await tauriExplain(body)
      if (res === null) return null
      handlers.onMeta?.({
        model: res.model,
        template: res.template,
        template_version: res.template_version,
      })
      handlers.onToken?.(res.explanation)
      handlers.onDone?.({ explanation: res.explanation, exercises: res.exercises })
      return true
    }
    const res = await fetch('/gec/explain/stream', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    })
    if (!res.ok) return null
    const reader = res.body?.getReader()
    if (!reader) return null
    const decoder = new TextDecoder()
    let buf = ''
    let event = ''
    for (;;) {
      const { done, value } = await reader.read()
      if (done) break
      buf += decoder.decode(value, { stream: true })
      const lines = buf.split('\n')
      buf = lines.pop() ?? ''
      for (const line of lines) {
        if (line.startsWith('event:')) {
          event = line.slice(6).trim()
        } else if (line.startsWith('data:')) {
          const data = line.slice(5).trim()
          if (!data || event === 'meta') continue
          try {
            const payload = JSON.parse(data)
            if (event === 'token') handlers.onToken?.(payload.token ?? '')
            else if (event === 'done') handlers.onDone?.(payload)
          } catch {
            // 忽略无法解析的 data 行
          }
        }
      }
    }
    return true
  },

  // ─── 学习知识管理（向量召回） ─────────────────────────────────────────────

  /** GET /gec/learned-knowledge?lang= — 列出指定语言的学习知识条目 */
  listLearnedKnowledge(lang: string): Promise<LearnedKnowledge[]> {
    if (inTauri) return tauri!.invoke('list_learned_knowledge', { lang }).then((r) => r as LearnedKnowledge[])
    return http.get<LearnedKnowledge[]>('/gec/learned-knowledge', { params: { lang } }).then((r) => r.data)
  },

  /** POST /gec/learned-knowledge — 添加学习知识条目（自动生成嵌入向量） */
  addLearnedKnowledge(body: {
    lang: string
    text: string
    error_type: string
    correction: string
    source?: string
  }): Promise<{ id: number }> {
    if (inTauri)
      return tauri!
        .invoke('add_learned_knowledge', {
          lang: body.lang,
          text: body.text,
          errorType: body.error_type,
          correction: body.correction,
          source: body.source ?? 'manual',
        })
        .then((r) => ({ id: r as number }))
    return http.post<{ id: number }>('/gec/learned-knowledge', body).then((r) => r.data)
  },

  /** DELETE /gec/learned-knowledge/:id — 删除指定知识条目 */
  removeLearnedKnowledge(id: number): Promise<{ ok: boolean }> {
    if (inTauri) return tauri!.invoke('remove_learned_knowledge', { id }).then(() => ({ ok: true }))
    return http.delete<{ ok: boolean }>(`/gec/learned-knowledge/${id}`).then((r) => r.data)
  },

  // ─── L3 特征模型训练飞轮（三期闭环：确认样本汇入 → 积累提醒 → 重训练） ───

  /** POST /gec/l3/collect — 采集一条飞轮样本（采纳 LLM 错误 = 正样本；干净句 = 负样本）
   *  非阻断：失败仅 console.warn，不抛错 */
  async l3Collect(body: {
    lang: string
    text: string
    label?: number
    error_type?: string
    source?: string
  }): Promise<{ added: boolean; total: number } | null> {
    try {
      if (inTauri)
        return (await tauri!.invoke('l3_collect', {
          lang: body.lang,
          text: body.text,
          label: body.label ?? 1,
          errorType: body.error_type ?? null,
          source: body.source ?? null,
        })) as { added: boolean; total: number }
      return await http.post<{ added: boolean; total: number }>('/gec/l3/collect', body).then((r) => r.data)
    } catch (e) {
      console.warn('[l3-flywheel] 样本采集失败（不影响主流程）', e)
      return null
    }
  },

  /** GET /gec/l3/status?lang= — 飞轮状态（样本数 + 上次重训练 + 当前模型 F1） */
  l3Status(lang: string): Promise<L3FlywheelStatus> {
    if (inTauri)
      return tauri!.invoke('l3_status', { lang }).then((r) => r as L3FlywheelStatus)
    return http.get<L3FlywheelStatus>('/gec/l3/status', { params: { lang } }).then((r) => r.data)
  },

  /** POST /gec/l3/retrain — 触发重训练（合并样本 → 重训练 → dev 评测 → 热切换） */
  l3Retrain(lang: string): Promise<L3RetrainResult> {
    if (inTauri)
      return tauri!.invoke('l3_retrain', { lang }).then((r) => r as L3RetrainResult)
    return http.post<L3RetrainResult>('/gec/l3/retrain', { lang }).then((r) => r.data)
  },

  /** POST /gec/feedback — 检测结果统一采纳 / 放弃（全部来源层）（桌面端：invoke error_feedback）
   *  采纳：llm → 规则蒸馏 / 知识 / anomaly；rule → 确认 + 示例补强；模型层 → 蒸馏 + L3 正样本；
   *  放弃：白名单 + 反馈留痕 + 反思报告（诊断 + 可执行建议）+ 模型层 L3 负样本 */
  errorFeedback(
    lang: string,
    error: ErrorItem,
    action: 'adopt' | 'reject',
    reason?: string,
    ctx?: { src_text: string; corrected_text: string },
    sessionId?: string,
  ): Promise<FeedbackResponse> {
    if (inTauri)
      return tauri!
        .invoke('error_feedback', {
          lang,
          error,
          action,
          reason: reason ?? null,
          ctx: ctx ?? null,
          sessionId: sessionId ?? null,
        })
        .then((r) => r as FeedbackResponse)
    return http
      .post<FeedbackResponse>('/gec/feedback', {
        lang,
        error,
        action,
        reason: reason ?? null,
        session_id: sessionId ?? null,
        ...(ctx ?? {}),
      })
      .then((r) => r.data)
  },

  /** POST /gec/feedback/action — 执行反思建议（停用规则 / 删示例 / 删知识 / L3 负样本）（桌面端：invoke feedback_action） */
  feedbackAction(
    action: string,
    payload: Record<string, unknown>,
  ): Promise<{ ok: boolean; message: string }> {
    if (inTauri)
      return tauri!
        .invoke('feedback_action', { action, payload })
        .then((r) => r as { ok: boolean; message: string })
    return http
      .post<{ ok: boolean; message: string }>('/gec/feedback/action', { action, payload })
      .then((r) => r.data)
  },

  /** POST /gec/feedback/reflect-llm — LLM 深度反思（{lang}_reflect 模板；与确定性反思分离）（桌面端：invoke reflect_llm） */
  reflectLlm(lang: string, error: ErrorItem, reason?: string): Promise<ReflectLlmResult> {
    if (inTauri)
      return tauri!
        .invoke('reflect_llm', { lang, error, reason: reason ?? null })
        .then((r) => r as ReflectLlmResult)
    return http
      .post<ReflectLlmResult>('/gec/feedback/reflect-llm', { lang, error, reason: reason ?? null })
      .then((r) => r.data)
  },

  /** GET /gec/feedback/history — 反馈历史（按规则/层聚合统计 + 最近明细）（桌面端：invoke feedback_history） */
  feedbackHistory(lang: string, limit = 50): Promise<FeedbackHistory> {
    if (inTauri)
      return tauri!.invoke('feedback_history', { lang, limit }).then((r) => r as FeedbackHistory)
    return http
      .get<FeedbackHistory>('/gec/feedback/history', { params: { lang, limit } })
      .then((r) => r.data)
  },

  // ─── 测评中心（进化中心 P0：层级归因 + 消融 + A/B + 漏斗） ───

  /** POST /gec/eval/run — 发起评测任务（返回 job_id；桌面端：invoke run_eval） */
  runEval(body: EvalRunRequest): Promise<{ job_id: string; status: string }> {
    if (inTauri)
      return tauri!.invoke('run_eval', { body }).then((r) => r as { job_id: string; status: string })
    return http.post<{ job_id: string; status: string }>('/gec/eval/run', body).then((r) => r.data)
  },

  /** GET /gec/eval/job/:id — 评测任务进度（轮询；桌面端：invoke eval_job） */
  evalJob(id: string): Promise<EvalJob> {
    if (inTauri) return tauri!.invoke('eval_job', { id }).then((r) => r as EvalJob)
    return http.get<EvalJob>(`/gec/eval/job/${id}`).then((r) => r.data)
  },

  /** GET /gec/eval/reports — 历史报告列表（桌面端：invoke list_eval_reports） */
  listEvalReports(): Promise<{ reports: EvalReportSummary[] }> {
    if (inTauri)
      return tauri!.invoke('list_eval_reports').then((r) => r as { reports: EvalReportSummary[] })
    return http.get<{ reports: EvalReportSummary[] }>('/gec/eval/reports').then((r) => r.data)
  },

  /** GET /gec/eval/report/:id — 报告详情（桌面端：invoke get_eval_report） */
  getEvalReport(id: string): Promise<EvalReport> {
    if (inTauri) return tauri!.invoke('get_eval_report', { id }).then((r) => r as EvalReport)
    return http.get<EvalReport>(`/gec/eval/report/${id}`).then((r) => r.data)
  },

  /** GET /gec/eval/compare?ids=a,b — 并排对比（E5 门：gold 指纹不一致/缺失即 400；
   *  附带 keys 侧文件时的基线增量列；桌面端不分发评测档案，明确报不支持） */
  evalCompare(ids: string[]): Promise<EvalCompareResponse> {
    if (inTauri)
      return Promise.reject(new Error('桌面端不分发评测报告档案；请在 Web / 网关形态使用并排对比'))
    return http
      .get<EvalCompareResponse>('/gec/eval/compare', { params: { ids: ids.join(',') } })
      .then((r) => r.data)
  },

  /** GET /gec/eval/layers — 各层贡献度报告（服务端直读报告档案，不需测评服务；
   *  桌面端不随包分发评测档案，明确报不支持而非静默空列表） */
  getEvalLayers(): Promise<EvalLayersResponse> {
    if (inTauri)
      return Promise.reject(new Error('桌面端不分发评测报告档案；请在 Web / 网关形态查看各层贡献度'))
    return http.get<EvalLayersResponse>('/gec/eval/layers').then((r) => r.data)
  },

  // ─── 离线臂（文件臂）：无 API 厂商的任务包导出 / 交付物回收 / 台账 ───

  /** POST /gec/eval/offline/export — 导出任务包（桌面端：invoke offline_export） */
  offlineExport(body: {
    benchmark: string
    split?: string | null
    confirm?: boolean
  }): Promise<OfflineExportResult> {
    if (inTauri) return tauri!.invoke('offline_export', { body }).then((r) => r as OfflineExportResult)
    return http.post<OfflineExportResult>('/gec/eval/offline/export', body).then((r) => r.data)
  },

  /** POST /gec/eval/offline/ingest — 回收厂商回传 .docx（base64；桌面端：invoke offline_ingest） */
  offlineIngest(body: {
    orun_id: string
    vendor: string
    artifact_base64: string
    force?: boolean
  }): Promise<OfflineIngestResult> {
    if (inTauri) return tauri!.invoke('offline_ingest', { body }).then((r) => r as OfflineIngestResult)
    return http.post<OfflineIngestResult>('/gec/eval/offline/ingest', body).then((r) => r.data)
  },

  /** GET /gec/eval/offline/runs — 离线任务包台账（桌面端：invoke offline_runs） */
  offlineRuns(): Promise<Record<string, OfflineRun>> {
    if (inTauri) return tauri!.invoke('offline_runs').then((r) => r as Record<string, OfflineRun>)
    return http.get<Record<string, OfflineRun>>('/gec/eval/offline/runs').then((r) => r.data)
  },

  /** GET /gec/eval/offline/package/:id — 任务包下载：web 端 blob 附件（文件名取
   *  content-disposition）；桌面端 invoke offline_package → base64 还原 Blob
   *  （传输差异与 media 侧同口径抹平） */
  async offlinePackageDownload(orunId: string): Promise<void> {
    let blob: Blob
    let filename = `task-${orunId}.docx`
    try {
      if (inTauri) {
        const p = (await tauri!.invoke('offline_package', { orunId })) as BinaryPayload
        blob = b64ToBlob(p)
      } else {
        const resp = await http.get(
          `/gec/eval/offline/package/${encodeURIComponent(orunId)}`,
          { responseType: 'blob' },
        )
        blob = resp.data as Blob
        const disposition = String(resp.headers?.['content-disposition'] ?? '')
        const match = disposition.match(/filename="?([^";]+)"?/)
        if (match?.[1]) filename = match[1]
      }
    } catch (e) {
      throw await normalizeBlobError(e)
    }
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    a.click()
    URL.revokeObjectURL(url)
  },

  // ─────────────────────────── 反思中心（P1） ───────────────────────────

  /** POST /gec/reflect/run — 生成反思报告（反馈聚合 + 测评证据 → 报告 + 建议队列） */
  runReflect(body: ReflectRunRequest): Promise<ReflectRunResponse> {
    if (inTauri) return tauri!.invoke('run_reflect', { body }).then((r) => r as ReflectRunResponse)
    return http.post<ReflectRunResponse>('/gec/reflect/run', body).then((r) => r.data)
  },

  /** GET /gec/reflect/reports — 反思报告历史（桌面端：invoke list_reflect_reports） */
  listReflectReports(lang?: string, limit = 20): Promise<{ reports: ReflectionReportSummary[] }> {
    if (inTauri)
      return tauri!
        .invoke('list_reflect_reports', { lang, limit })
        .then((r) => r as { reports: ReflectionReportSummary[] })
    const q = new URLSearchParams()
    if (lang) q.set('lang', lang)
    q.set('limit', String(limit))
    return http
      .get<{ reports: ReflectionReportSummary[] }>(`/gec/reflect/reports?${q.toString()}`)
      .then((r) => r.data)
  },

  /** GET /gec/reflect/report/:id — 报告详情（桌面端：invoke get_reflect_report） */
  getReflectReport(id: number): Promise<ReflectionReportFull> {
    if (inTauri) return tauri!.invoke('get_reflect_report', { id }).then((r) => r as ReflectionReportFull)
    return http.get<ReflectionReportFull>(`/gec/reflect/report/${id}`).then((r) => r.data)
  },

  /** GET /gec/reflect/suggestions — 建议队列（桌面端：invoke list_reflect_suggestions） */
  listReflectSuggestions(
    status?: string,
    lang?: string,
    limit = 50,
  ): Promise<{ suggestions: ReflectionSuggestionRow[] }> {
    if (inTauri)
      return tauri!
        .invoke('list_reflect_suggestions', { status, lang, limit })
        .then((r) => r as { suggestions: ReflectionSuggestionRow[] })
    const q = new URLSearchParams()
    if (status) q.set('status', status)
    if (lang) q.set('lang', lang)
    q.set('limit', String(limit))
    return http
      .get<{ suggestions: ReflectionSuggestionRow[] }>(`/gec/reflect/suggestions?${q.toString()}`)
      .then((r) => r.data)
  },

  /** PUT /gec/reflect/suggestion/:id — 更新建议状态（P2 消费入口） */
  updateReflectSuggestion(id: number, status: string): Promise<{ id: number; status: string }> {
    if (inTauri)
      return tauri!
        .invoke('update_reflect_suggestion', { id, status })
        .then((r) => r as { id: number; status: string })
    return http
      .put<{ id: number; status: string }>(`/gec/reflect/suggestion/${id}`, { status })
      .then((r) => r.data)
  },

  // ─────────────────────────── 训练中心（P2） ───────────────────────────

  /** POST /gec/train/pool — 领域池构建（模型层反馈 + 飞轮样本 + 增强器） */
  trainBuildPool(body: { lang: string; clean_sentences?: string[] }): Promise<TrainPoolResponse> {
    if (inTauri) return tauri!.invoke('train_build_pool', { body }).then((r) => r as TrainPoolResponse)
    return http.post<TrainPoolResponse>('/gec/train/pool', body).then((r) => r.data)
  },

  /** POST /gec/train/llm-data — LLM 训练数据构建（SFT JSONL） */
  trainBuildLlmData(body: { lang: string; arm?: string }): Promise<TrainLlmDataResponse> {
    if (inTauri)
      return tauri!.invoke('train_build_llm_data', { body }).then((r) => r as TrainLlmDataResponse)
    return http.post<TrainLlmDataResponse>('/gec/train/llm-data', body).then((r) => r.data)
  },

  /** POST /gec/train/l3/retrain — L3 重训练（feature-model 飞轮） */
  trainRunL3Retrain(body: { lang: string }): Promise<TrainL3RetrainResponse> {
    if (inTauri)
      return tauri!.invoke('train_run_l3_retrain', { body }).then((r) => r as TrainL3RetrainResponse)
    return http.post<TrainL3RetrainResponse>('/gec/train/l3/retrain', body).then((r) => r.data)
  },

  /** POST /gec/train/lexicon/apply — 词表条件化入库（条件化排除条目） */
  trainApplyLexicon(
    body: {
      lang: string
      rule_id?: string
      words?: string[]
      suggestion_id?: number
      check_ablation?: boolean
    },
  ): Promise<TrainLexiconApplyResponse> {
    if (inTauri)
      return tauri!.invoke('train_apply_lexicon', { body }).then((r) => r as TrainLexiconApplyResponse)
    return http.post<TrainLexiconApplyResponse>('/gec/train/lexicon/apply', body).then((r) => r.data)
  },

  /** POST /gec/train/suggestion/:id/run — P1 → P2 消费入口（建议 → 训练作业） */
  trainRunSuggestion(suggestionId: number): Promise<TrainRunSuggestionResponse> {
    if (inTauri)
      return tauri!
        .invoke('train_run_suggestion', { body: { suggestion_id: suggestionId } })
        .then((r) => r as TrainRunSuggestionResponse)
    return http
      .post<TrainRunSuggestionResponse>(`/gec/train/suggestion/${suggestionId}/run`, {})
      .then((r) => r.data)
  },

  /** GET /gec/train/jobs — 训练作业列表（新 → 旧） */
  listTrainingJobs(
    lang?: string,
    status?: string,
    limit = 50,
  ): Promise<{ jobs: TrainingJobRow[] }> {
    if (inTauri)
      return tauri!
        .invoke('train_list_jobs', { lang, status, limit })
        .then((r) => r as { jobs: TrainingJobRow[] })
    const q = new URLSearchParams()
    if (lang) q.set('lang', lang)
    if (status) q.set('status', status)
    q.set('limit', String(limit))
    return http
      .get<{ jobs: TrainingJobRow[] }>(`/gec/train/jobs?${q.toString()}`)
      .then((r) => r.data)
  },

  /** GET /gec/train/job/:id — 训练作业详情 */
  getTrainingJob(id: number): Promise<{ job: TrainingJobRow }> {
    if (inTauri) return tauri!.invoke('train_get_job', { id }).then((r) => r as { job: TrainingJobRow })
    return http.get<{ job: TrainingJobRow }>(`/gec/train/job/${id}`).then((r) => r.data)
  },
  /** POST /gec/eval/contributions — 层级贡献测量（消融 Δ 常态化；桌面端：invoke eval_contributions） */
  evalContributions(body: {
    benchmark?: string | null
    split?: string | null
    arm?: string | null
    mode?: string | null
  }): Promise<ContributionResponse> {
    if (inTauri) return tauri!.invoke('eval_contributions', { body }).then((r) => r as ContributionResponse)
    return http.post<ContributionResponse>('/gec/eval/contributions', body).then((r) => r.data)
  },

  /** POST /gec/round/evaluate — 轮次自动评估（提案 或 「无需行动」）（桌面端：invoke round_evaluate） */
  roundEvaluate(body: { lang: string; report_id?: string | null }): Promise<RoundEvaluateResponse> {
    if (inTauri) return tauri!.invoke('round_evaluate', { body }).then((r) => r as RoundEvaluateResponse)
    return http.post<RoundEvaluateResponse>('/gec/round/evaluate', body).then((r) => r.data)
  },

  /** GET /gec/rounds — 轮次列表（新 → 旧）（桌面端：invoke round_list） */
  roundList(lang?: string, status?: string, limit = 50): Promise<{ rounds: OptimizationRound[] }> {
    if (inTauri)
      return tauri!.invoke('round_list', { lang, status, limit }).then((r) => r as { rounds: OptimizationRound[] })
    const q = new URLSearchParams()
    if (lang) q.set('lang', lang)
    if (status) q.set('status', status)
    q.set('limit', String(limit))
    return http.get<{ rounds: OptimizationRound[] }>(`/gec/rounds?${q.toString()}`).then((r) => r.data)
  },

  /** GET /gec/round/:id — 轮次详情（桌面端：invoke round_get） */
  roundGet(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_get', { id }).then((r) => r as { round: OptimizationRound })
    return http.get<{ round: OptimizationRound }>(`/gec/round/${id}`).then((r) => r.data)
  },

  /** POST /gec/round/:id/confirm — 人工确认门（proposed → confirmed）（桌面端：invoke round_confirm） */
  roundConfirm(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_confirm', { id }).then((r) => r as { round: OptimizationRound })
    return http.post<{ round: OptimizationRound }>(`/gec/round/${id}/confirm`, {}).then((r) => r.data)
  },

  /** POST /gec/round/:id/reject — 人工拒绝（proposed → rejected）（桌面端：invoke round_reject） */
  roundReject(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_reject', { id }).then((r) => r as { round: OptimizationRound })
    return http.post<{ round: OptimizationRound }>(`/gec/round/${id}/reject`, {}).then((r) => r.data)
  },

  /** POST /gec/round/:id/execute — 执行轮次动作（confirmed → running → 终态）（桌面端：invoke round_execute） */
  roundExecute(id: number): Promise<{ round: OptimizationRound }> {
    if (inTauri) return tauri!.invoke('round_execute', { id }).then((r) => r as { round: OptimizationRound })
    return http.post<{ round: OptimizationRound }>(`/gec/round/${id}/execute`, {}).then((r) => r.data)
  },
  /** 轮次报告（聚合：背景 + 各动作完整作业结果 + 执行后测评证据） */
  roundReport(id: number): Promise<RoundReport> {
    if (inTauri) return tauri!.invoke('round_report', { id }).then((r) => r as RoundReport)
    return http.get<RoundReport>(`/gec/round/${id}/report`).then((r) => r.data)
  },

  // ── §7 可观测性：request_summary 账本只读面（纯 GET，无副作用） ──────────────

  /** GET /gec/observability/alerts — 24h 窗口两路告警（完整性 / 质量） */
  observabilityAlerts(): Promise<ObservabilityAlerts> {
    return http.get<ObservabilityAlerts>('/gec/observability/alerts').then((r) => r.data)
  },

  /** GET /gec/observability/summary?days=N — day × 规则指纹聚合看板数据 */
  observabilitySummary(days: number): Promise<ObservabilityDayRow[]> {
    return http
      .get<ObservabilityDayRow[]>(`/gec/observability/summary?days=${days}`)
      .then((r) => r.data)
  },

  /** GET /gec/observability/sources?lang= — 线上 source 归因（反馈日志按来源聚合；
   *  采纳归因挂来源/provider 身份，§5 步 6） */
  observabilitySources(lang: string): Promise<ObservabilitySourcesResponse> {
    return http
      .get<ObservabilitySourcesResponse>(
        `/gec/observability/sources?lang=${encodeURIComponent(lang)}`,
      )
      .then((r) => r.data)
  },

  // ─── 进化中心 · 端点管理（api-server routes/providers.rs；画布 N01–N04） ───
  // 桌面端不随包分发外部校对端点运行时：每个面都明确报错，不走 http。

  /** GET /gec/providers — 身份枚举 + 端点列表（密钥脱敏为 has_key；熔断态实时） */
  providersList(): Promise<ProvidersView> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .get<ProvidersView>('/gec/providers')
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/endpoints — upsert 端点（配置变更 ⇒ E6 门与上线态失效） */
  providersUpsert(payload: ProviderUpsertRequest): Promise<ProviderEndpointView> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .post<ProviderEndpointView>('/gec/providers/endpoints', payload)
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/probe — 样例句实调（N03：映射率预览 + can_go_live；
   *  通过则服务端已持久化 gate_passed；离线模式 403） */
  providersProbe(id: string, sampleText: string): Promise<ProbeResponse> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .post<ProbeResponse>('/gec/providers/probe', { endpoint_id: id, sample_text: sampleText })
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/endpoints/:id/enabled — 上下线（未过 E6 门服务端回 409 拒上线） */
  providersSetEnabled(id: string, enabled: boolean): Promise<ProviderEndpointView> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .post<ProviderEndpointView>(`/gec/providers/endpoints/${encodeURIComponent(id)}/enabled`, {
        enabled,
      })
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** DELETE /gec/providers/endpoints/:id — 删除（评测报告引用检查 → 409，原文展示） */
  providersDelete(id: string): Promise<{ deleted: string }> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .delete<{ deleted: string }>(`/gec/providers/endpoints/${encodeURIComponent(id)}`)
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  // ─── 生产外部审校渠道（第五批，画布 provider-workflow；桌面端不随包分发） ───

  /** GET /gec/providers/channel — 渠道设置段 */
  providersChannelGet(): Promise<ProviderChannelSettings> {
    if (inTauri) return Promise.reject(new Error('外部审校渠道暂不在桌面端提供'))
    return http
      .get<ProviderChannelSettings>('/gec/providers/channel')
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** PUT /gec/providers/channel — 渠道设置写入（非法枚举/未知实例 → 400） */
  providersChannelSet(payload: ProviderChannelSettings): Promise<ProviderChannelSettings> {
    if (inTauri) return Promise.reject(new Error('外部审校渠道暂不在桌面端提供'))
    return http
      .put<ProviderChannelSettings>('/gec/providers/channel', payload)
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/channel — 后台渐进合并执行（detect 成功后发起；
   *  离线 403 / 未启用未上线 409；成功返回已融合结果 + 缺口标注） */
  providersChannelRun(payload: {
    lang: string
    text: string
    local_errors: ErrorItem[]
    gray_spans?: [number, number][]
  }): Promise<ChannelRunResponse> {
    if (inTauri) return Promise.reject(new Error('外部审校渠道暂不在桌面端提供'))
    return http
      .post<ChannelRunResponse>('/gec/providers/channel', payload, { timeout: 120_000 })
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  // ── 载体（图片）审校：MULTIMODAL.md §7 面板 / §8 设置 ──────────────────────
  // 链路只有一份（`media-flow` crate）：Web 端打 api-server 的 HTTP，桌面端 invoke
  // 同一套编排 + 本地检测级联。字节流差异：HTTP 走 octet-stream，invoke 只能传
  // JSON → 上传用 base64，预览 / 导出产物回传 `{ content_type, data_b64 }`。

  /** POST /gec/media/probes — 各家工具 + 视觉档就绪探测（只读，不写文件） */
  mediaProbes(): Promise<MediaProbes> {
    if (inTauri) return tauri!.invoke('media_probes').then((r) => r as MediaProbes)
    return http.post<MediaProbes>('/gec/media/probes').then((r) => r.data)
  },

  /** POST /gec/media/inspect?filename= — 上传前能力探测（尺寸 / 文字层 / 可编辑性） */
  mediaInspect(filename: string, data: Uint8Array): Promise<MediaInspectResult> {
    if (inTauri)
      return tauri!
        .invoke('media_inspect', { filename, dataB64: bytesToB64(data) })
        .then((r) => r as MediaInspectResult)
    return http
      .post<MediaInspectResult>('/gec/media/inspect', data, {
        params: { filename },
        headers: { 'Content-Type': 'application/octet-stream' },
      })
      .then((r) => r.data)
  },

  /** POST /gec/media/jobs?filename= — 建 job 并后台跑全链路（副本隔离，**永不改原件**）；
   *  返回 job 供轮询。视觉档上传前压缩（`vision_max_edge` / `vision_max_bytes`），
   *  但整页转写仍受网关排队影响 → 上传本身给 3 分钟 */
  mediaCreateJob(body: {
    filename: string
    data: Uint8Array
    apply_mode?: MediaApplyMode
    lang?: string
    level?: number
    force_llm?: boolean
    category?: string
    /** 工作模式（§15.1）：缺省走设置里的 `media.mode`；不可用时后端报错并给出退路，不会静默换档 */
    mode?: MediaMode
  }): Promise<MediaJob> {
    if (inTauri)
      return tauri!
        .invoke('media_create_job', {
          filename: body.filename,
          dataB64: bytesToB64(body.data),
          applyMode: body.apply_mode ?? null,
          lang: body.lang ?? null,
          level: body.level ?? null,
          forceLlm: body.force_llm ?? null,
          category: body.category ?? null,
          mode: body.mode ?? null,
        })
        .then((r) => r as MediaJob)
    return http
      .post<MediaJob>('/gec/media/jobs', body.data, {
        params: {
          filename: body.filename,
          ...(body.apply_mode ? { apply_mode: body.apply_mode } : {}),
          ...(body.lang ? { lang: body.lang } : {}),
          ...(body.level !== undefined ? { level: body.level } : {}),
          ...(body.force_llm !== undefined ? { force_llm: body.force_llm } : {}),
          ...(body.category ? { category: body.category } : {}),
          ...(body.mode ? { mode: body.mode } : {}),
        },
        headers: { 'Content-Type': 'application/octet-stream' },
        timeout: 180000,
      })
      .then((r) => r.data)
  },

  /** GET /gec/media/jobs — job 列表（创建时间倒序） */
  mediaJobs(): Promise<MediaJob[]> {
    if (inTauri) return tauri!.invoke('media_jobs').then((r) => r as MediaJob[])
    return http.get<MediaJob[]>('/gec/media/jobs').then((r) => r.data)
  },

  /** 桌面端拖放导入：Finder 拖入的文件直接按路径建 job（Web 形态不可用） */
  mediaCreateJobFromPath(body: {
    path: string
    apply_mode?: MediaApplyMode
    lang?: string
    level?: number
    force_llm?: boolean
    category?: string
    mode?: MediaMode
  }): Promise<MediaJob> {
    if (!inTauri) return Promise.reject(new Error('拖放导入仅桌面端可用'))
    return tauri!
      .invoke('media_create_job_from_path', {
        path: body.path,
        applyMode: body.apply_mode ?? null,
        lang: body.lang ?? null,
        level: body.level ?? null,
        forceLlm: body.force_llm ?? null,
        category: body.category ?? null,
        mode: body.mode ?? null,
      })
      .then((r) => r as MediaJob)
  },

  /** 原生右键上下文菜单（桌面端；Web 形态返回 null 走默认右键）。
   *  kind：history / error / media-job；返回选中的项 id（如 ctx:history:load），未选择 = null */
  showContextMenu(kind: 'history' | 'error' | 'media-job'): Promise<string | null> {
    if (!inTauri) return Promise.resolve(null)
    return tauri!.invoke('show_context_menu', { kind }).then((r) => (r as string | null) ?? null)
  },

  /** 同步原生窗口背景色（日/夜），消除暗色冷启动闪浅色底；Web 形态 no-op */
  setWindowTheme(dark: boolean): void {
    if (inTauri) void tauri!.invoke('set_window_theme', { dark }).catch(() => {})
  },

  /** 帮助菜单「检查更新…」：手动触发即时检查（桌面端专属） */
  checkUpdateNow(): Promise<void> {
    if (!inTauri) return Promise.reject(new Error('检查更新仅桌面端可用'))
    return tauri!.invoke('check_update_now').then(() => undefined)
  },

  /** GET /gec/media/jobs/:id — 状态轮询（stage 到终态即停） */
  mediaJob(id: string): Promise<MediaJob> {
    if (inTauri) return tauri!.invoke('media_job', { id }).then((r) => r as MediaJob)
    return http.get<MediaJob>(`/gec/media/jobs/${encodeURIComponent(id)}`).then((r) => r.data)
  },

  /** POST /gec/media/jobs/:id/apply — 回写（默认 Overlay，幂等：重跑先清历史 mark-* 层） */
  mediaApply(id: string, applyMode?: MediaApplyMode): Promise<MediaJob> {
    if (inTauri)
      return tauri!
        .invoke('media_apply', { id, applyMode: applyMode ?? null })
        .then((r) => r as MediaJob)
    return http
      .post<MediaJob>(`/gec/media/jobs/${encodeURIComponent(id)}/apply`, applyMode ? { apply_mode: applyMode } : {}, {
        timeout: 180000,
      })
      .then((r) => r.data)
  },

  /** 预览图地址（`result.png`，无则回退副本原件）——给 `<img>` 直接用 */
  mediaPreviewUrl(id: string): string {
    return `/gec/media/jobs/${encodeURIComponent(id)}/preview`
  },

  /** 预览字节（blob）：回退原件时后端给的是 `application/octet-stream`，
   *  直接塞 `<img>` 会被浏览器按类型拒掉 → 取字节自建 objectURL，顺便可下载。
   *  桌面端：invoke media_preview 回传 `{ content_type, data_b64 }` → 还原成 Blob */
  async mediaPreviewBlob(id: string): Promise<Blob> {
    if (inTauri) {
      const p = (await tauri!.invoke('media_preview', { id })) as BinaryPayload
      return b64ToBlob(p)
    }
    try {
      const resp = await http.get<Blob>(`/gec/media/jobs/${encodeURIComponent(id)}/preview`, {
        responseType: 'blob',
        timeout: 120000,
      })
      return resp.data as Blob
    } catch (e) {
      throw await normalizeBlobError(e)
    }
  },

  /** POST /gec/media/report — 勾选后的结果汇成正误表（JSON / Markdown / HTML / docx） */
  mediaReport(body: MediaReportBody): Promise<MediaReportResult> {
    if (inTauri)
      return tauri!.invoke('media_report', { body }).then((r) => r as MediaReportResult)
    return http
      .post<MediaReportResult>('/gec/media/report', body, { timeout: 180000 })
      .then((r) => r.data)
  },

  /** 导出产物下载地址（format = json | md | html | docx）——仅 Web 端可用 */
  mediaReportUrl(id: string, format: 'json' | 'md' | 'html' | 'docx'): string {
    return `/gec/media/reports/${encodeURIComponent(id)}?format=${format}`
  },

  /** 导出产物落盘：Web 端 fetch + 浏览器下载；桌面端弹原生「另存为」后写文件
   *  （与资源包导出同一口径）。取消返回 null */
  async downloadMediaReport(
    reportId: string,
    format: 'json' | 'md' | 'html' | 'docx',
    filename: string,
  ): Promise<PackExportResult | null> {
    if (inTauri) {
      const ext = format === 'md' ? 'md' : format
      const target = (await tauri!
        .invoke('plugin:dialog|save', {
          options: {
            title: `导出正误表（${format}）`,
            defaultPath: filename,
            filters: [{ name: `正误表 ${format}`, extensions: [ext] }],
          },
        })
        .catch(() => null)) as string | null
      if (!target) return null
      const r = (await tauri!.invoke('media_report_file', {
        reportId,
        format,
        path: target,
      })) as BinaryPayload
      return { filename: target, size_bytes: Number(r.size_bytes ?? 0) }
    }
    const resp = await http.get<Blob>(this.mediaReportUrl(reportId, format), {
      responseType: 'blob',
      timeout: 180000,
    })
    const url = URL.createObjectURL(resp.data as Blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    a.click()
    URL.revokeObjectURL(url)
    return { filename, size_bytes: (resp.data as Blob).size }
  },

  // ── 文档级审校作业（doc-detect-flow）──────────────────────────
  // 说明：桌面端 Tauri 命令镜像暂未提供，统一走内嵌 api-server HTTP

  docJobCreate(body: {
    lang: string
    text: string
    budget?: 'full' | 'economical'
    cache?: boolean
  }): Promise<DocJobCreated> {
    return http.post<DocJobCreated>('/gec/doc-jobs', body, { timeout: 120000 }).then((r) => r.data)
  },
  docJobList(limit = 20): Promise<{ jobs: DocJobListItem[] }> {
    return http
      .get<{ jobs: DocJobListItem[] }>('/gec/doc-jobs', { params: { limit } })
      .then((r) => r.data)
  },
  docJobGet(id: string): Promise<DocJobDetail> {
    return http.get<DocJobDetail>(`/gec/doc-jobs/${encodeURIComponent(id)}`).then((r) => r.data)
  },
  docJobResults(id: string): Promise<DocJobResults> {
    return http
      .get<DocJobResults>(`/gec/doc-jobs/${encodeURIComponent(id)}/results`)
      .then((r) => r.data)
  },
  docJobCancel(id: string): Promise<{ ok: boolean }> {
    return http
      .post<{ ok: boolean }>(`/gec/doc-jobs/${encodeURIComponent(id)}/cancel`)
      .then((r) => r.data)
  },
  docJobRetry(id: string): Promise<{ ok: boolean; reset_chunks: number }> {
    return http
      .post<{ ok: boolean; reset_chunks: number }>(`/gec/doc-jobs/${encodeURIComponent(id)}/retry`)
      .then((r) => r.data)
  },
  /** SSE 进度流 URL（EventSource 直连；断线自动重连由调用方处理） */
  docJobEventsUrl(id: string): string {
    return `/gec/doc-jobs/${encodeURIComponent(id)}/events`
  },
  // ── 站点巡检（只读：patrol/ 数据文件；巡检由 site-patrol CLI 执行）──
  patrolSites(): Promise<{
    sites: {
      site: { domain: string; shape: string; scheme?: string; authorized?: boolean; note?: string; added?: string }
      summary: { patrolled: boolean; pages: number; pages_with_sig: number; sig_total: number; resolved: number; last_run: string }
    }[]
  }> {
    return http.get('/patrol/sites').then((r) => r.data)
  },
  patrolState(domain: string): Promise<{
    domain: string
    last_run: string | null
    resolved: string[]
    pages: { url: string; n_sig: number; sigs: string[]; sha: string }[]
  }> {
    return http.get('/patrol/state', { params: { domain } }).then((r) => r.data)
  },
  patrolReports(): Promise<{ reports: { run: string }[] }> {
    return http.get('/patrol/reports').then((r) => r.data)
  },
  patrolPageIssues(domain: string, url: string): Promise<{
    url: string
    http?: number
    chars?: number
    dead?: boolean
    issues?: { type: string; rule_id: string | null; message: string; original: string; suggestion: string; context: string }[]
    error?: string
  }> {
    return http.get('/patrol/page-issues', { params: { domain, url } }).then((r) => r.data)
  },
  patrolReport(run: string): Promise<{ run: string; md: string }> {
    return http.get('/patrol/report', { params: { run } }).then((r) => r.data)
  },
  patrolAdd(body: {
    domain: string
    authorized?: boolean
    note?: string
    // 不传 shape 等形态字段 = 后台 probe 自动适配；传了则显式字段优先
    scheme?: string
    shape?: string
    columns?: string[]
    article_re?: string
    url_template?: string
    seeds?: string[]
    id_range?: number[]
    max_pages?: number
  }): Promise<{ site: Record<string, unknown>; probe_notes: string[] }> {
    return http.post('/patrol/sites', body).then((r) => r.data)
  },
  patrolRun(domain: string, deep = false): Promise<{ job_id: string; status: string }> {
    return http.post('/patrol/run', { domain, deep }).then((r) => r.data)
  },
  patrolJobs(): Promise<{
    jobs: {
      id: string
      domain: string
      status: string
      started_at: string
      finished_at: string | null
      exit_code: number | null
      deep?: boolean
      log_lines: number
    }[]
  }> {
    return http.get('/patrol/jobs').then((r) => r.data)
  },
  patrolJob(id: string, offset = 0): Promise<{
    id: string
    domain: string
    status: string
    started_at: string
    finished_at: string | null
    exit_code: number | null
    log_lines: number
    log: string[]
  }> {
    return http.get(`/patrol/job/${encodeURIComponent(id)}`, { params: { offset } }).then((r) => r.data)
  },
  patrolJobCancel(id: string): Promise<{ id: string; status: string }> {
    return http.post(`/patrol/job/${encodeURIComponent(id)}/cancel`).then((r) => r.data)
  },
}

