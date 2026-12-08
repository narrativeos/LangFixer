/**
 * 工作场景与角色（能力位门控，见 lib/caps.ts）：设置面板「工作场景与角色」段的逻辑。
 * 核心工作区共享；学习 / 编校 / 运营三个扩展按需开关。
 * ops 在 web 形态解锁需 token 验证（POST /gec/ops/unlock，服务端防线是 token 鉴权端点）；
 * 桌面端本地单用户直接解锁。
 */
import { ref } from 'vue'
import { errMsg } from '../lib/err'
import { identity } from '../lib/auth'
import { markOpsUserChoice, markOpsSessionUnlocked } from '../lib/caps'
import { toast } from '../ui/toast'
import { api, isTauri } from '../api/client'
import { useGecStore } from '../stores/gec'

export function useOpsCaps() {
  const store = useGecStore()
  const showOpsToken = ref(false)
  const opsToken = ref('')
  const opsUnlocking = ref(false)
  const opsUnlockError = ref('')
  const showOpsKey = ref(false)

  function onCapToggle(key: 'learning' | 'proofreading' | 'ops', value: boolean) {
    if (key !== 'ops') {
      store.setCap(key, value)
      return
    }
    // 用户拨过开关即记录意图，后续不再自动置位
    markOpsUserChoice()
    if (!value) {
      store.setCap('ops', false)
      showOpsToken.value = false
      return
    }
    // 桌面端本地单用户直接置位；web 形态超管写端点已受服务端鉴权，同样免 token 过场
    if (isTauri || identity.value.admin) {
      store.setCap('ops', true)
      return
    }
    // web 形态非超管：先展示内联 token 验证表单，验证通过才真正开启
    showOpsToken.value = true
  }

  async function unlockOps() {
    opsUnlocking.value = true
    opsUnlockError.value = ''
    try {
      await api.opsUnlock(opsToken.value || undefined)
      store.setCap('ops', true)
      markOpsSessionUnlocked() // 非超管：解锁只在本会话生效，不留设备级痕迹
      showOpsToken.value = false
      opsToken.value = ''
      toast('已解锁平台运营功能', 'ok')
    } catch (e) {
      opsUnlockError.value = errMsg(e)
    } finally {
      opsUnlocking.value = false
    }
  }

  return {
    showOpsToken,
    opsToken,
    opsUnlocking,
    opsUnlockError,
    showOpsKey,
    onCapToggle,
    unlockOps,
  }
}
