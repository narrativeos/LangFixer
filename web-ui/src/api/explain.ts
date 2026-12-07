/**
 * API 域：LLM 讲解与复查——explain / 流式讲解 / 灰区复查 / 讲解反馈
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { AdoptResult, ErrorItem, ExplainResponse, LlmExplainStreamHandlers } from '../types'
import { http, inTauri, isAxiosStatus, tauri } from './transport'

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

export const explainApi = {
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
      if (isAxiosStatus(e, 503)) return null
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

}
