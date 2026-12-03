<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import Editor from '../components/Editor.vue'
import PreviewPanel from '../components/PreviewPanel.vue'
import ResultsPanel from '../components/ResultsPanel.vue'
import HistoryPanel from '../components/HistoryPanel.vue'
import { LSegmented } from '../ui'
import { useGecStore } from '../stores/gec'

/**
 * 工作台壳主体(v2):左侧校样画布(编辑 ⇄ 校样两态,同一份文本),
 * 右侧实用面板(摘要 ⇄ 历史)。历史不再占独立视图,收纳为 rail 页签;
 * ⌘F(工具栏「检索历史」)通过全局事件切到历史页签并聚焦搜索框。
 */
const store = useGecStore()

type CanvasMode = 'edit' | 'proof'
const canvasMode = ref<CanvasMode>('edit')
const canvasOptions: { value: CanvasMode; label: string }[] = [
  { value: 'edit', label: '编辑' },
  { value: 'proof', label: '校样' },
]

type RailTab = 'summary' | 'history'
const railTab = ref<RailTab>('summary')
const railOptions: { value: RailTab; label: string }[] = [
  { value: 'summary', label: '摘要' },
  { value: 'history', label: '历史' },
]

function focusHistory() {
  railTab.value = 'history'
}
onMounted(() => window.addEventListener('langfixer:focus-history-search', focusHistory))
onBeforeUnmount(() => window.removeEventListener('langfixer:focus-history-search', focusHistory))
</script>

<template>
  <div class="l-workbench">
    <section class="l-canvas" :aria-label="canvasMode === 'edit' ? '编辑' : '校样'">
      <div class="l-canvas-col">
        <div class="l-canvas-head">
          <LSegmented v-model="canvasMode" :options="canvasOptions" />
          <span v-if="canvasMode === 'proof' && store.resultsStale" class="l-canvas-note">
            文本已改动,标记可能过期,按 ⌘Enter 重新检测
          </span>
        </div>
        <Editor v-show="canvasMode === 'edit'" />
        <PreviewPanel v-show="canvasMode === 'proof'" />
      </div>
    </section>

    <aside class="l-rail" aria-label="摘要与历史">
      <div class="l-rail-head">
        <LSegmented v-model="railTab" :options="railOptions" />
      </div>
      <div class="l-rail-body">
        <ResultsPanel v-show="railTab === 'summary'" />
        <HistoryPanel v-show="railTab === 'history'" :lang="store.lang" />
      </div>
    </aside>
  </div>
</template>

<style scoped>
/* 全宽窗口的版面：文档编辑器式三层——画布通铺、纸居中、纸周围只留对称留白；
   纸宽 = 76ch 行宽 + 纸面内衬，所以窗口加宽只长留白不长行长；
   meta/操作条/图例落在纸宽轨上，与纸缘对齐 */
.l-canvas-col {
  font-size: var(--fs-lg); /* 供 calc() 里的 ch 与正文同度量 */
  width: 100%;
  max-width: calc(76ch + var(--doc-pad-x) * 2 + 2px);
  margin-inline: auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}
.l-canvas-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  font-size: var(--fs-ui);
}
.l-canvas-note {
  font-size: var(--fs-sm);
  color: var(--warn-ink);
}
.l-rail-head {
  display: flex;
  align-items: center;
}
</style>
