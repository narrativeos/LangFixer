<script setup lang="ts">
/** LSelect：Reka Select 家族行为层。公共面不变：modelValue/options/
 * disabled/ariaLabel + update:modelValue；类名 l-select 保留在触发器上，
 * 调用方零改动。
 * 换到的：受控组合键盘（方向键/首字母定位）、portal 防裁切、列表语义。
 * 值映射：原语值域 string，出栈按 String() 反查回原类型。
 * 原生 <select> 退役；下拉面板样式为新增（.l-select-content 家族）。
 *
 * 关键纪律：SelectItem 的 render 是 createBlock(CollectionItem) 包装——
 * 半挂载态（vnode 有组件壳、实例 null）在 keyed children 卸载时会炸
 * Vue 内核 unmountComponent。Content 家族改为 v-if 打开才挂（本地 open
 * 态镜像 SelectRoot 事件），关闭/切视图时 DOM 里只有 Trigger 一棵树。 */
import { computed, ref } from 'vue'
import {
  SelectRoot, SelectTrigger, SelectPortal, SelectContent,
  SelectViewport, SelectItem, SelectItemText,
} from 'reka-ui'

const props = defineProps<{
  modelValue: string | number
  options: { value: string | number; label: string }[]
  disabled?: boolean
  ariaLabel?: string
}>()
const emit = defineEmits<{ 'update:modelValue': [value: string | number] }>()

const open = ref(false)
const currentLabel = computed(
  () => props.options.find((o) => o.value === props.modelValue)?.label ?? '',
)
function onOpenChange(v: boolean) {
  open.value = v
}
function onChange(v: string) {
  const hit = props.options.find((o) => String(o.value) === v)
  if (hit) emit('update:modelValue', hit.value)
}
</script>

<template>
  <SelectRoot
    :model-value="String(modelValue)"
    :disabled="disabled"
    :aria-label="ariaLabel"
    @update:model-value="onChange"
    @update:open="onOpenChange"
  >
    <SelectTrigger class="l-select l-select-trigger">
      <span class="l-select-value">{{ currentLabel }}</span>
    </SelectTrigger>
    <SelectPortal v-if="open">
      <SelectContent class="l-select-content" position="popper">
        <SelectViewport>
          <SelectItem
            v-for="o in options"
            :key="String(o.value)"
            :value="String(o.value)"
            class="l-select-item"
          >
            <SelectItemText>{{ o.label }}</SelectItemText>
          </SelectItem>
        </SelectViewport>
      </SelectContent>
    </SelectPortal>
  </SelectRoot>
</template>
