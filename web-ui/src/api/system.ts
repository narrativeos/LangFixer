/**
 * API 域：系统面——语言列表 / 应用设置 / 依赖服务启停
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { AppSettings, DepStatus, DepsSnapshot, LanguageInfo, SettingsTestResult, SettingsTestTarget, UpdateSettingsBody } from '../types'
import { http, inTauri, tauri } from './transport'

export const systemApi = {
  listLanguages(): Promise<LanguageInfo[]> {
    if (inTauri) return tauri!.invoke('languages').then((r) => r as LanguageInfo[])
    return http.get<LanguageInfo[]>('/gec/languages').then((r) => r.data)
  },

  /** POST /gec/detect（桌面端：invoke detect）；支持可选 category 过滤 + 漏报强制兜底（forceLlm）
   *  + 忽略缓存重检（refresh：跳过服务端 LRU / 历史复用，强制实检）；
   *  Web 端支持 signal 取消；level>=2 或 forceLlm 时超时放宽到 180s（LLM 兜底常超 60s） */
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
}
