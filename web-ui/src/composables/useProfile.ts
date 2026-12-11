/**
 * 我的档案（学习者画像：母语 + 自评 CEFR → 注入 LLM 讲解 prompt / 缺省档位）+ 删除当前会话。
 * 画像挂在会话上：无会话 ID 时本地生成（PUT profile / get_session 两端都会自动建档）。
 * 删除会话（C4）：级联移除会话与错题；复习进度（全局记忆）保留。
 * 弹窗配额只留给 发布 / 删资源包 / 回滚：这里用行内两步确认。
 */
import { ref } from 'vue'
import { errMsg } from '../lib/err'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import { useGecStore } from '../stores/gec'

const CEFR_LEVELS = ['A1', 'A2', 'B1', 'B2', 'C1', 'C2']

export function useProfile() {
  const store = useGecStore()
  const profileNative = ref('')
  const profileCefr = ref('')
  const profileSaving = ref(false)
  const profileError = ref('')
  const sessionDeleting = ref(false)
  const pendingDeleteCount = ref<number | null>(null)

  const cefrOptions = [
    { value: '', label: '未评估（讲解默认从最基础的档位开始）' },
    ...CEFR_LEVELS.map((c) => ({ value: c, label: c })),
  ]
  const NATIVE_OPTIONS = ['中文', 'English', '日本語', '한국어', 'français', 'español', 'Deutsch']

  /** 画像挂在会话上：无会话 ID 时本地生成（PUT profile / get_session 两端都会自动建档） */
  function ensureSessionId(): string {
    return store.ensureSessionId()
  }

  async function loadProfile() {
    if (!store.sessionId) return
    try {
      const rec = await api.getSession(store.sessionId, store.lang)
      profileNative.value = rec.meta.native_language ?? ''
      profileCefr.value = rec.meta.cefr ?? ''
    } catch {
      // REST 形态会话不存在（404）：按空档案处理，保存时自动建档
    }
  }
  void loadProfile()

  async function askDeleteCurrentSession() {
    const id = store.sessionId
    if (!id) return
    sessionDeleting.value = true
    try {
      const mistakes = await api.listSessionMistakes(id)
      pendingDeleteCount.value = mistakes.length
    } catch (e) {
      profileError.value = errMsg(e)
    } finally {
      sessionDeleting.value = false
    }
  }

  async function confirmDeleteCurrentSession() {
    const id = store.sessionId
    if (!id) return
    pendingDeleteCount.value = null
    sessionDeleting.value = true
    try {
      await api.deleteSession(id)
      store.sessionId = ''
      profileNative.value = ''
      profileCefr.value = ''
      toast('当前会话已删除；复习进度已保留', 'ok')
    } catch (e) {
      profileError.value = errMsg(e)
    } finally {
      sessionDeleting.value = false
    }
  }

  async function saveProfile() {
    profileSaving.value = true
    profileError.value = ''
    try {
      const id = ensureSessionId()
      const rec = await api.updateSessionProfile(id, {
        lang: store.lang,
        native_language: profileNative.value || undefined,
        cefr: profileCefr.value || undefined,
      })
      profileNative.value = rec.meta.native_language ?? profileNative.value
      profileCefr.value = rec.meta.cefr ?? profileCefr.value
      toast('档案已保存：AI 讲解会自动贴合你的水平', 'ok')
    } catch (e) {
      profileError.value = errMsg(e)
    } finally {
      profileSaving.value = false
    }
  }

  function setProfileCefr(v: string | number) {
    profileCefr.value = String(v)
  }

  return {
    profileNative,
    profileCefr,
    profileSaving,
    profileError,
    cefrOptions,
    NATIVE_OPTIONS,
    ensureSessionId,
    sessionDeleting,
    pendingDeleteCount,
    askDeleteCurrentSession,
    confirmDeleteCurrentSession,
    saveProfile,
    setProfileCefr,
  }
}
