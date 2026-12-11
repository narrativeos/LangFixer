/**
 * L3 训练飞轮（三期闭环）：确认样本积累 → 重训练提醒 → 重训练 → 热切换。
 * 设置面板「快速定案 · 训练飞轮」段；依赖核心表单的「启用特征模型」开关
 * （l3Enabled 关闭时不拉状态、飞轮段整体不渲染）。
 */
import { ref, watch, onMounted, type Ref } from 'vue'
import { errMsg } from '../lib/err'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import type { L3FlywheelStatus } from '../types'

export function useFlywheel(l3Enabled: Ref<boolean>) {
  const flywheelLang = ref('zh')
  const flywheelStatus = ref<L3FlywheelStatus | null>(null)
  const flywheelLoading = ref(false)
  const retraining = ref(false)
  const retrainMsg = ref('')
  let retrainTimer: ReturnType<typeof setTimeout> | null = null

  const flywheelLangOptions: { value: string; label: string }[] = [
    { value: 'zh', label: '中文' },
    { value: 'en', label: '英文' },
  ]

  /** 加载飞轮状态（feature-model 不可达时降级展示本地样本数） */
  async function loadFlywheelStatus() {
    if (!l3Enabled.value) {
      flywheelStatus.value = null
      return
    }
    flywheelLoading.value = true
    try {
      flywheelStatus.value = await api.l3Status(flywheelLang.value)
    } catch {
      flywheelStatus.value = null
    } finally {
      flywheelLoading.value = false
    }
  }

  /** 触发重训练：合并确认样本 → 重训练 → dev 评测 → F1 未退化则热切换 */
  async function doRetrain() {
    retraining.value = true
    retrainMsg.value = ''
    try {
      const res = await api.l3Retrain(flywheelLang.value)
      if (res.swapped) {
        const before = res.before_f1 != null ? res.before_f1.toFixed(3) : '—'
        const after = res.after_f1 != null ? res.after_f1.toFixed(3) : '—'
        retrainMsg.value = `模型已重训练并热切换（dev F1 ${before} → ${after}；合并 ${res.samples?.confirmed ?? 0} 条确认样本）`
        toast(retrainMsg.value, 'ok')
      } else {
        retrainMsg.value = `重训练完成但未切换模型：${res.reason ?? '无法评测'}（保留旧模型）`
        toast(retrainMsg.value, 'warn')
      }
      await loadFlywheelStatus()
    } catch (e) {
      retrainMsg.value = `重训练失败：${errMsg(e)}`
      toast(retrainMsg.value, 'danger')
    } finally {
      retraining.value = false
      if (retrainTimer) clearTimeout(retrainTimer)
      retrainTimer = setTimeout(() => {
        retrainMsg.value = ''
      }, 20000)
    }
  }

  // 特征模型启用时自动加载飞轮状态
  watch(l3Enabled, (v) => {
    if (v) void loadFlywheelStatus()
  })
  onMounted(() => {
    void loadFlywheelStatus()
  })

  return {
    flywheelLang,
    flywheelLangOptions,
    flywheelStatus,
    flywheelLoading,
    retraining,
    retrainMsg,
    loadFlywheelStatus,
    doRetrain,
  }
}
