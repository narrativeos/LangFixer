/**
 * API 域：桌面端专属——右键菜单 / 窗口主题 / 手动检查更新（Web 形态 no-op）
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import { inTauri, tauri } from './transport'

export const desktopApi = {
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
}
