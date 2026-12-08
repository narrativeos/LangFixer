<script setup lang="ts" generic="T extends string | number">
/** LSegmented：Reka Tabs 家族上的行为层（S3，方案见 docs/UI_REKA_MIGRATION.md）。
 * 公共面不变：modelValue/options/disabled + update:modelValue，类名
 * l-segmented / l-seg-disabled 保留，13 个调用方零改动。
 * 换到的：方向键 roving tabindex、TabsIndicator 动效钩子、
 * tablist 语义内建（role/aria-selected 由原语供给，CSS 选择器照旧命中）。
 * 值映射：原语值域是 string，出栈时按 String() 反查回原类型 T。 */
import { TabsRoot, TabsList, TabsTrigger } from 'reka-ui'

const props = defineProps<{
  modelValue: T
  options: { value: T; label: string }[]
  disabled?: boolean
}>()
const emit = defineEmits<{ 'update:modelValue': [value: T] }>()

function onChange(v: string) {
  const hit = props.options.find((o) => String(o.value) === v)
  if (hit) emit('update:modelValue', hit.value)
}
</script>

<template>
  <TabsRoot :model-value="String(modelValue)" :disabled="disabled"
            @update:model-value="onChange">
    <TabsList class="l-segmented" :class="{ 'l-seg-disabled': disabled }">
      <TabsTrigger v-for="o in options" :key="String(o.value)"
                   :value="String(o.value)" :disabled="disabled">
        {{ o.label }}
      </TabsTrigger>
    </TabsList>
  </TabsRoot>
</template>