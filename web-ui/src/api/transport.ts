/**
 * API 传输层：axios 实例（401 门禁拦截器 / 中文错误消息置换）、blob 错误还原、
 * 字节↔base64 抹平（Tauri invoke 只走 JSON）、Tauri 桌面端内部 invoke 与事件订阅。
 * 各域模块从这里取传输能力；业务方法在各自的域文件里。
 */
import axios from 'axios'

export const http = axios.create({ baseURL: '/', timeout: 60000 })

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
export function rethrowApiError(e: unknown): never {
  const body = (e as { response?: { data?: { error?: string } } })?.response?.data
  if (body?.error) throw new Error(body.error)
  throw e
}

/** 错误是否为指定状态码的 HTTP 错误（域模块的 503 之类分支判定用） */
export function isAxiosStatus(e: unknown, status: number): boolean {
  return axios.isAxiosError(e) && e.response?.status === status
}

/** responseType: 'blob' 时错误响应体也是 Blob → 读回文本还原为常规 Error（保留服务端错误消息） */
export async function normalizeBlobError(e: unknown): Promise<unknown> {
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

/** 载体（图片 / PDF / Word）审校两端都可用：链路在 `media-flow` crate 里只有一份——
 *  Web 端打 api-server 的 HTTP，桌面端 invoke `desktop-app/src/media.rs` 的同一套编排
 *  （注入的是本地检测级联）。字节传输差异由下面两个 helper 抹平：`invoke` 只能走 JSON */
export interface BinaryPayload {
  content_type: string
  data_b64: string
  size_bytes?: number
}

/** Uint8Array → base64（分块：整图几 MB，直接 spread 会爆调用栈） */
export function bytesToB64(data: Uint8Array): string {
  let bin = ''
  const chunk = 0x8000
  for (let i = 0; i < data.length; i += chunk) {
    bin += String.fromCharCode(...data.subarray(i, i + chunk))
  }
  return btoa(bin)
}

/** `{ content_type, data_b64 }` → Blob（预览图 / 导出产物） */
export function b64ToBlob(p: BinaryPayload): Blob {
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
export const tauri = (
  typeof window !== 'undefined' ? (window as unknown as { __TAURI_INTERNALS__?: TauriInternals }) : undefined
)?.__TAURI_INTERNALS__
export const inTauri = !!tauri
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
