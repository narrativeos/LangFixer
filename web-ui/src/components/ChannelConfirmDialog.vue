<script setup lang="ts">
/**
 * P01 按批实调授权弹窗（第五批 provider-workflow）：
 * 批 = 当前文档。首次向外部端点发送数据需显式批准；批准后同批后续
 * 数据集直接标「已批准」继续，不再逐句拦截（docs/EVAL_PROVIDERS.md §7）。
 * 取消 = 本批不外呼，本地结果不受影响。
 */
import { computed, ref, watch } from 'vue'
import { LButton, LCheckbox, LDialog } from '../ui'
import { api, isTauri } from '../api/client'
import { useGecStore } from '../stores/gec'
import type { ProviderEndpointView } from '../types'

const store = useGecStore()
const approved = ref(false)
const endpoints = ref<ProviderEndpointView[]>([])

const visible = computed(() => store.channel.confirmDocKey !== '')
watch(visible, (v) => {
  approved.value = false
  if (v) void loadEndpoints()
})

async function loadEndpoints() {
  if (isTauri || endpoints.value.length > 0) return
  try {
    endpoints.value = (await api.providersList()).endpoints
  } catch {
    endpoints.value = [] // 拉不到清单不拦授权：按设置里的实例 id 展示
  }
}

/** 本批将实调的端点摘要：身份@实例（臂名）；拉不到端点表时退化为裸 id */
const selected = computed(() => {
  const ids = store.channel.settings?.endpoints ?? []
  return ids.map((id) => {
    const ep = endpoints.value.find((e) => e.id === id)
    return ep ? `${ep.identity}@${ep.id}（臂 ${ep.arm_name}）` : id
  })
})

const FORM_LABELS: Record<string, string> = {
  parallel: '全文平级（每句都送）',
  fallback: '灰区分流位（只送本地拿不准的灰区句）',
  both: '两者并存',
}
const formLabel = computed(() => FORM_LABELS[store.channel.settings?.form ?? 'parallel'])

function onVisible(v: boolean) {
  // Esc / 点遮罩关闭 = 本批不外呼
  if (!v) store.cancelChannel()
}
</script>

<template>
  <LDialog :visible="visible" title="外部审校：本批实调确认" width="560px" @update:visible="onVisible">
    <p>
      外部审校渠道已开启。本批（当前文档）将向下列端点
      <b>实调（按句计费）</b>，每文档上限
      {{ store.channel.settings?.per_doc_limit ?? '—' }} 句。
    </p>
    <p class="sub">形态：{{ formLabel }}。本地级联结果已出并正常展示；外部结果只后台并入，独报行仅供参考、永不自动替换。</p>
    <ul class="channel-confirm__eps">
      <li v-for="e in selected" :key="e">{{ e }}</li>
    </ul>
    <p class="hint">批准后本批后续数据集不再逐个拦（标「已批准」直接继续）；要改策略请在设置「外部审校渠道」关闭后另开新批。</p>
    <LCheckbox v-model="approved" label="我知悉实调按句计费，批准将本批句段发送至上述端点。" />
    <template #footer>
      <LButton @click="store.cancelChannel()">本批不外呼</LButton>
      <LButton variant="primary" :disabled="!approved" @click="store.confirmChannel()">授权 · 开始</LButton>
    </template>
  </LDialog>
</template>

<style scoped>
.channel-confirm__eps {
  margin: var(--space-2) 0;
  padding-left: 1.4em;
  color: var(--text-2);
}
.hint {
  color: var(--muted);
  font-size: var(--fs-sm);
  margin: var(--space-2) 0;
}
</style>
