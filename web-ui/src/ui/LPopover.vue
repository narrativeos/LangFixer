<script setup lang="ts">
/** LPopover：Reka UI Popover 原语上的行为层（调研 2026-12-08 选型落地首件）。
 * 公共面与手写版逐字一致：align 属性 / #trigger="{toggle,open}" /
 * #default="{close}" / 类名 l-popover__panel——8 个调用方零改动。
 * 换来的：ESC 与外点关闭、焦点管理、floating-ui 定位（翻转/防溢出）进原语。 */
import { ref } from 'vue'
import { PopoverRoot, PopoverAnchor, PopoverContent } from 'reka-ui'

withDefaults(defineProps<{ align?: 'start' | 'end' }>(), { align: 'start' })

const open = ref(false)
function toggle() {
  open.value = !open.value
}
function close() {
  open.value = false
}
</script>

<template>
  <PopoverRoot v-model:open="open">
    <PopoverAnchor as="span" class="l-popover">
      <slot name="trigger" :toggle="toggle" :open="open" />
    </PopoverAnchor>
    <PopoverContent
      v-if="open"
      class="l-popover__panel"
      side="bottom"
      :side-offset="6"
      :align="align"
    >
      <slot :close="close" />
    </PopoverContent>
  </PopoverRoot>
</template>