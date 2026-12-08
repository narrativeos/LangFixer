<script setup lang="ts">
/** LDialog：Reka Dialog 家族行为层（S5 收编）。公共面不变：visible/title/
 * width + update:visible；h2 标题、默认插槽、footer 插槽、类名 l-dialog/
 * l-dialog__foot 保留，调用方零改动。
 * 换到的：portal 防裁切、焦点圈闭、ESC、外点关闭（pointer-down-outside）。
 * 原生 <dialog> 的 showModal/top-layer 退役；::backdrop 换成真实
 * DialogOverlay 元素（类名 l-dialog-overlay，样式在 ui.css 里对应迁移）。 */
import {
  DialogRoot, DialogPortal, DialogOverlay, DialogContent, DialogTitle,
} from 'reka-ui'

defineProps<{ visible: boolean; title: string; width?: string }>()
const emit = defineEmits<{ 'update:visible': [value: boolean] }>()
</script>

<template>
  <DialogRoot :open="visible" @update:open="emit('update:visible', $event)">
    <DialogPortal>
      <DialogOverlay class="l-dialog-overlay" />
      <DialogContent
        class="l-dialog"
        :style="width ? { width } : undefined"
        @pointer-down-outside="emit('update:visible', false)"
      >
        <DialogTitle as="h2" class="l-dialog__title">{{ title }}</DialogTitle>
        <div class="l-dialog__body"><slot /></div>
        <menu class="l-dialog__foot"><slot name="footer" /></menu>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>