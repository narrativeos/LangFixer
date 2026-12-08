<script setup lang="ts">
/** LSwitch：Reka SwitchRoot 行为层（S4）。公共面不变：modelValue/disabled/
 * ariaLabel + update:modelValue；类名 l-switch/l-on 与旋钮 <i /> 保留，
 * 调用方与 ui.css 零改动。换到的：role=switch 语义、data-state 状态钩子、
 * 强制点选与键盘语义进原语。 */
import { SwitchRoot } from 'reka-ui'

defineProps<{ modelValue: boolean; disabled?: boolean; ariaLabel?: string }>()
const emit = defineEmits<{ 'update:modelValue': [value: boolean] }>()
</script>

<template>
  <SwitchRoot
    :model-value="modelValue"
    :disabled="disabled"
    :aria-label="ariaLabel"
    class="l-switch"
    :class="{ 'l-on': modelValue }"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <i />
  </SwitchRoot>
</template>