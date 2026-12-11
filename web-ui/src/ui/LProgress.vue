<script setup lang="ts">
/** LProgress：Reka ProgressRoot 行为层。公共面不变：value（0..1 小数）+
 * 类名 l-progress；换到的：role=progressbar / aria-valuenow 语义进原语。
 * 指示条以 <i> 渲染（as="i"），ui.css 的 .l-progress > i 选择器照旧命中。 */
import { computed } from 'vue'
import { ProgressRoot, ProgressIndicator } from 'reka-ui'

const props = defineProps<{ value: number }>()
const pct = computed(() => Math.min(100, Math.max(0, props.value * 100)))
</script>

<template>
  <ProgressRoot :model-value="pct" class="l-progress">
    <ProgressIndicator as="i" :style="{ width: `${pct}%` }" />
  </ProgressRoot>
</template>