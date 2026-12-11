<script setup lang="ts" generic="T extends Record<string, any>">
/** LTable：TanStack Table（排序逻辑）+ vue-virtual（虚拟滚动）的行为层
 * （S6，方案见 docs/UI_REKA_MIGRATION.md）。公共面不变：columns/rows/
 * rowKey/selection/selected/compact + 三个 emit + `col-{key}` 插槽，
 * 类名 l-table/l-compact/l-selected/l-sort 保留，调用方零改动。
 * 换到的：排序进 column helper（sortingFn 可扩展）、行模型受管、
 * >300 行自动虚拟滚动（动态行高测量、上探滚动父容器——本应用滚动
 * 发生在 .l-main 等内层容器而非 window）。
 * 行为差异登记：排序点击循环由 asc↔desc 变为 asc→desc→无（TanStack
 * 'auto' 默认循环），视觉指示不变。 */
import { computed, ref } from 'vue'
import {
  useTable, tableFeatures, rowSortingFeature, createSortedRowModel,
} from '@tanstack/vue-table'
import { useVirtualizer } from '@tanstack/vue-virtual'
import type { LColumn } from './types'

const props = withDefaults(
  defineProps<{
    columns: LColumn<T>[]
    rows: T[]
    rowKey?: string
    selection?: 'multiple'
    selected?: (string | number)[]
    compact?: boolean
  }>(),
  { compact: false, selected: () => [] },
)
const emit = defineEmits<{
  'update:selected': [keys: (string | number)[]]
  'row-click': [row: T, index: number]
  'row-contextmenu': [row: T, index: number, e: MouseEvent]
}>()

function keyOf(row: T, i: number): string | number {
  return props.rowKey ? (row[props.rowKey] as string | number) : i
}
const isSelected = (row: T, i: number) => props.selected.includes(keyOf(row, i))

function toggle(row: T, i: number, append: boolean) {
  const k = keyOf(row, i)
  const cur = props.selected
  const next = append
    ? cur.includes(k)
      ? cur.filter((x) => x !== k)
      : [...cur, k]
    : cur.length === 1 && cur[0] === k
      ? []
      : [k]
  emit('update:selected', next)
}
function toggleAll() {
  emit(
    'update:selected',
    props.selected.length === props.rows.length ? [] : props.rows.map((r, i) => keyOf(r, i)),
  )
}
function onRowClick(row: T, i: number, e: MouseEvent) {
  if (props.selection === 'multiple' && (e.metaKey || e.ctrlKey || e.shiftKey)) {
    toggle(row, i, e.metaKey || e.ctrlKey)
    return
  }
  if (props.selection === 'multiple') toggle(row, i, false)
  emit('row-click', row, i)
}

/* ── 排序：TanStack 行模型（保持旧比较语义：null/undefined 恒最小） ── */
function legacyCompare(rowA: any, rowB: any, columnId: string): number {
  const av = rowA.getValue?.(columnId) ?? rowA.original?.[columnId]
  const bv = rowB.getValue?.(columnId) ?? rowB.original?.[columnId]
  if (av === bv) return 0
  return (av === null || av === undefined ? -1 : av > bv ? 1 : -1)
}

const table = useTable({
  features: tableFeatures({
    rowSortingFeature,
    sortedRowModel: createSortedRowModel(),
  }),
  get columns() {
    return props.columns.map((c) => ({
      accessorKey: c.key,
      ...(c.sortable ? { sortFn: legacyCompare } : {}),
    }))
  },
  get data() {
    return props.rows
  },
})
const sortedRows = computed(() => table.getRowModel().rows)

function sortIndicator(key: string): string {
  const s = table.getColumn(key)?.getIsSorted() as false | 'asc' | 'desc' | undefined
  return s === 'asc' ? ' ↑' : s === 'desc' ? ' ↓' : ''
}
function sortBy(key: string) {
  table.getColumn(key)?.toggleSorting(false)
}

/* ── 虚拟滚动：>300 行自动启用，动态行高，上探真实滚动父容器 ── */
const VIRTUAL_THRESHOLD = 300
const rootEl = ref<HTMLTableElement | null>(null)
const virtualized = computed(() => props.rows.length > VIRTUAL_THRESHOLD)

function findScrollParent(el: HTMLElement | null): HTMLElement {
  let n = el?.parentElement ?? null
  while (n && n !== document.body) {
    const s = getComputedStyle(n)
    if (/(auto|scroll|overlay)/.test(s.overflowY)) return n
    n = n.parentElement
  }
  return document.body
}

const virtualizer = useVirtualizer(
  computed(() => ({
    count: sortedRows.value.length,
    getScrollElement: () => (virtualized.value ? findScrollParent(rootEl.value) : (rootEl.value ?? document.body)),
    estimateSize: () => 34,
    overscan: 15,
  })),
)
const virtualItems = computed(() => (virtualized.value ? virtualizer.value.getVirtualItems() : []))
const startPad = computed(() =>
  virtualized.value && virtualItems.value.length ? (virtualItems.value[0]?.start ?? 0) : 0,
)
const endPad = computed(() => {
  if (!virtualized.value || !virtualItems.value.length) return 0
  const last = virtualItems.value[virtualItems.value.length - 1]!
  return Math.max(0, virtualizer.value.getTotalSize() - last.end)
})
function measureRow(el: any) {
  if (virtualized.value && el) virtualizer.value.measureElement(el as Element)
}
const colspan = computed(() => props.columns.length + (props.selection === 'multiple' ? 1 : 0))
</script>

<template>
  <table ref="rootEl" class="l-table" :class="{ 'l-compact': compact }">
    <thead>
      <tr>
        <th v-if="selection === 'multiple'" style="width: 34px">
          <input
            type="checkbox"
            style="accent-color: var(--accent)"
            :checked="rows.length > 0 && selected.length === rows.length"
            @change="toggleAll"
          />
        </th>
        <th
          v-for="c in columns"
          :key="c.key"
          :style="{ width: c.width, textAlign: c.align }"
        >
          <button v-if="c.sortable" type="button" class="l-sort" @click="sortBy(c.key)">
            {{ c.label }}{{ sortIndicator(c.key) }}
          </button>
          <template v-else>{{ c.label }}</template>
        </th>
      </tr>
    </thead>
    <tbody>
      <tr v-if="startPad" :aria-hidden="true" :style="{ height: `${startPad}px` }">
        <td :colspan="colspan" />
      </tr>
      <tr
        v-for="vi in virtualized ? virtualItems : sortedRows.map((_, i) => ({ index: i }))"
        :key="keyOf(sortedRows[vi.index]!.original, vi.index)"
        :ref="virtualized ? measureRow : undefined"
        :data-index="vi.index"
        :class="{ 'l-selected': isSelected(sortedRows[vi.index]!.original, vi.index) }"
        @click="onRowClick(sortedRows[vi.index]!.original, vi.index, $event)"
        @contextmenu="emit('row-contextmenu', sortedRows[vi.index]!.original, vi.index, $event)"
      >
        <td v-if="selection === 'multiple'">
          <input
            type="checkbox"
            style="accent-color: var(--accent)"
            :checked="isSelected(sortedRows[vi.index]!.original, vi.index)"
            @click.stop
            @change="toggle(sortedRows[vi.index]!.original, vi.index, true)"
          />
        </td>
        <td v-for="c in columns" :key="c.key" :style="{ textAlign: c.align }">
          <slot :name="`col-${c.key}`" :row="sortedRows[vi.index]!.original" :index="vi.index">
            {{ sortedRows[vi.index]!.original[c.key] }}
          </slot>
        </td>
      </tr>
      <tr v-if="endPad" :aria-hidden="true" :style="{ height: `${endPad}px` }">
        <td :colspan="colspan" />
      </tr>
    </tbody>
  </table>
</template>