/**
 * API 客户端门面：各域模块（auth / detect / media / eval …）组合出 api 对象。
 * 对外表面不变：`import { api, isTauri, tauriListen, type Whoami } from './client'`。
 * 传输层（axios 实例 / 拦截器 / Tauri 抹平）在 transport.ts。
 */
import { authApi } from './auth'
import { systemApi } from './system'
import { detectApi } from './detect'
import { rulesApi } from './rules'
import { knowledgeApi } from './knowledge'
import { explainApi } from './explain'
import { historyApi } from './history'
import { tablesApi } from './tables'
import { sessionApi } from './session'
import { learnedApi } from './learned'
import { feedbackApi } from './feedback'
import { evalApi } from './eval'
import { reflectionApi } from './reflection'
import { trainingApi } from './training'
import { observabilityApi } from './observability'
import { providersApi } from './providers'
import { mediaApi } from './media'
import { desktopApi } from './desktop'
import { docJobsApi } from './docjobs'
import { patrolApi } from './patrol'

export { isTauri, tauriListen } from './transport'
export type { Whoami } from './auth'

export const api = {
  ...authApi,
  ...systemApi,
  ...detectApi,
  ...rulesApi,
  ...knowledgeApi,
  ...explainApi,
  ...historyApi,
  ...tablesApi,
  ...sessionApi,
  ...learnedApi,
  ...feedbackApi,
  ...evalApi,
  ...reflectionApi,
  ...trainingApi,
  ...observabilityApi,
  ...providersApi,
  ...mediaApi,
  ...desktopApi,
  ...docJobsApi,
  ...patrolApi,
}
