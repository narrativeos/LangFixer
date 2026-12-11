/**
 * 设置测试：各项配置的连通性 / 可用性测试（探测本身只读；表单有未保存修改时先自动保存）。
 * 依赖核心表单的 formIsDirty / save（「所见即所测」：表单已填但测试报未配置的误解要消掉）。
 */
import { ref } from 'vue'
import { errMsg } from '../lib/err'
import { api } from '../api/client'
import type { SettingsTestResult, SettingsTestTarget } from '../types'

/** 测试目标 → 展示名称（「测试全部」逐项结果用） */
const TEST_LABELS: Record<string, string> = {
  hanlp: '文本处理服务',
  llm: 'AI 复查',
  decision: '快速定案',
  l3: '快速定案',
  embedding: '知识查询',
  tables_dir: '决策表目录',
  lexicons_dir: '词表目录',
  all: '全部项目',
}

export function useSettingsProbe(opts: {
  isDirty: () => boolean
  save: () => Promise<boolean>
}) {
  const testing = ref<Partial<Record<SettingsTestTarget, boolean>>>({})
  const testResults = ref<Partial<Record<SettingsTestTarget, SettingsTestResult>>>({})

  /** 对指定配置项发起一次真实探测（服务可达 + 响应符合预期）
   *
   *  测试探测的是服务端**已保存**的设置；若表单有未保存修改，
   *  先自动保存再测试（所见即所测），避免「表单已填但测试报未配置」的误解。
   */
  async function runTest(target: SettingsTestTarget) {
    if (opts.isDirty()) {
      const ok = await opts.save()
      if (!ok) {
        testResults.value[target] = {
          target,
          ok: false,
          message: '设置未保存（自动保存失败），未发起测试；请修正错误后重试',
          latency_ms: 0,
        }
        return
      }
    }
    testing.value[target] = true
    try {
      testResults.value[target] = await api.testSetting(target)
    } catch (e) {
      testResults.value[target] = {
        target,
        ok: false,
        message: `测试请求失败：${errMsg(e)}`,
        latency_ms: 0,
      }
    } finally {
      testing.value[target] = false
    }
  }

  return { TEST_LABELS, testing, testResults, runTest }
}
