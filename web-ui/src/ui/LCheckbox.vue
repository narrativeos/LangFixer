<script setup lang="ts">
/** LCheckbox：Reka CheckboxRoot 行为层。公共面不变：modelValue/disabled/
 * label + update:modelValue；换到的：role=checkbox 语义、data-state 钩子、
 * 键盘与强制点选进原语。保留 <label> 外壳（as="label"）——点击文字即切换
 * 的原生行为不丢。ui.css 的原生 input 规则退役，新增 .l-checkbox-box。 */
import { CheckboxRoot, CheckboxIndicator } from 'reka-ui'

defineProps<{ modelValue: boolean; disabled?: boolean; label?: string }>()
const emit = defineEmits<{ 'update:modelValue': [value: boolean] }>()
</script>

<template>
  <label class="l-checkbox">
    <CheckboxRoot
      as="label"
      :model-value="modelValue"
      :disabled="disabled"
      class="l-checkbox-box"
      @update:model-value="emit('update:modelValue', Boolean($event))"
    >
      <CheckboxIndicator as="i" class="l-checkbox-mark">✓</CheckboxIndicator>
    </CheckboxRoot>
    <span v-if="label">{{ label }}</span>
  </label>
</template>