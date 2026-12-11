<script setup lang="ts">
/** 历史报告 tab（R01–R03）：报告列表 / A-B 对比 / provider 矩阵。
 *  纯展示接线：状态与动作经父组件压平的 :ctx 注入（绑定对象 = 各 composable 的 ref/函数，
 *  解构后模板内裸名照用）；样式随段搬入本文件 <style scoped>。 */
import { armLabel, diffCols, reportCols, reportLabel } from '../../lib/evalDisplay'
import { fmtNum, formatWhen, pct } from '../../lib/format'
import { LButton, LEmpty, LSection, LSelect, LTable, LTag } from '../../ui'

const props = defineProps<{ ctx: Record<string, any> }>()
const {
  activeTab,
  asStr,
  compareA,
  compareB,
  compareOptions,
  diffRows,
  gotoReport,
  matrixCols,
  matrixEntries,
  matrixLoading,
  openCompare,
  openMatrix,
  reportA,
  reportB,
  reports,
  reportsLoading,
  reportsView,
  resetToStart,
  serviceDown,
} = props.ctx

</script>

<template>
    <!-- ══════════════════════ 历史报告 tab ══════════════════════ -->
    <div v-show="activeTab === 'reports'">
      <!-- R02 A/B 对比 -->
      <LSection
        v-if="reportsView === 'compare' && reportA && reportB"
        :title="`A/B 对比（${armLabel(reportA.arm)} vs ${armLabel(reportB.arm)}）`"
        desc="两份报告并排对比；Δ = B − A，正值表示 B 更好。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="reportsView = 'list'">‹ 返回历史报告</LButton>
        </div>
        <LTable :columns="diffCols" :rows="diffRows" compact>
          <template #col-a="{ row }">{{ row.a.toFixed(3) }}</template>
          <template #col-b="{ row }">{{ row.b.toFixed(3) }}</template>
          <template #col-delta="{ row }">
            <b :class="row.delta >= 0 ? 'delta-up' : 'delta-down'">{{ row.delta >= 0 ? '+' : '' }}{{ row.delta.toFixed(3) }}</b>
          </template>
        </LTable>
      </LSection>

      <!-- R03 provider 矩阵（C03） -->
      <LSection
        v-else-if="reportsView === 'matrix' && matrixEntries.length"
        title="provider 矩阵（C03）"
        desc="同一套题、同 gold 指纹下每臂最新报告并排；增量列 = 相对 current 基线多召回 / 多误报（C03 契约门）。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="reportsView = 'list'">‹ 返回历史报告</LButton>
        </div>
        <LTable :columns="matrixCols" :rows="matrixEntries" row-key="id" compact>
          <template #col-f_beta="{ row }">{{ fmtNum(row.f_beta) }}</template>
          <template #col-incremental_recall="{ row }">{{
            row.baseline ? '—' : row.incremental_recall == null ? '—' : pct(row.incremental_recall)
          }}</template>
          <template #col-incremental_fp="{ row }">{{
            row.baseline || row.incremental_fp == null ? '—' : row.incremental_fp
          }}</template>
          <template #col-latency_ms_p95="{ row }">{{
            row.latency_ms_p95 == null ? '—' : `${row.latency_ms_p95}ms`
          }}</template>
          <template #col-consistency="{ row }">{{
            row.baseline || row.consistency == null ? '—' : pct(row.consistency)
          }}</template>
          <template #col-note="{ row }">
            <LTag v-if="row.baseline" tone="accent">基线</LTag>
            <LTag v-if="row.contamination === 'possible'" tone="warn">污染不可排除</LTag>
            <LTag v-if="row.smoke_only">仅冒烟</LTag>
          </template>
        </LTable>
      </LSection>

      <!-- R01 历史报告列表 -->
      <LSection v-else title="历史报告" desc="点报告名查看成绩；选两份可 A/B 对比。">
        <p v-if="reportsLoading" class="hint">加载中…</p>
        <LEmpty
          v-else-if="!reports.length && !serviceDown"
          text="还没有历史报告"
          hint="发起一次评测后，报告会出现在这里（顶部带白话解读）。"
        >
          <template #action>
            <LButton variant="primary" @click="resetToStart">去发起评测</LButton>
          </template>
        </LEmpty>
        <LTable v-else :columns="reportCols" :rows="reports" row-key="id" compact>
          <template #col-id="{ row }">
            <LButton variant="ghost" size="sm" :title="`${row.id}（点击查看）`" @click="gotoReport(row.id)">
              {{ reportLabel(row) }}
            </LButton>
          </template>
          <template #col-ts="{ row }"><span class="hint">{{ formatWhen(row.ts) }}</span></template>
          <template #col-f_beta="{ row }">{{ row.f_beta?.toFixed(3) ?? '—' }}</template>
          <template #col-p_strict="{ row }">{{ row.p_strict?.toFixed(3) ?? '—' }}</template>
          <template #col-r_strict="{ row }">{{ row.r_strict?.toFixed(3) ?? '—' }}</template>
          <template #col-llm_reach="{ row }">{{ pct(row.llm_reach) }}</template>
        </LTable>
        <div v-if="reports.length" class="compare-row">
          <LSelect
            class="compare-select"
            :model-value="compareA"
            :options="compareOptions"
            @update:model-value="compareA = asStr($event)"
          />
          <LSelect
            class="compare-select"
            :model-value="compareB"
            :options="compareOptions"
            @update:model-value="compareB = asStr($event)"
          />
          <LButton size="sm" :disabled="!compareA || !compareB" @click="openCompare">对比</LButton>
          <LButton
            size="sm"
            :loading="matrixLoading"
            title="当前基准、同 gold 指纹（E5 门）下每臂最新报告并排；provider 臂附增量召回/增量 FP/一致率/p95"
            @click="openMatrix"
          >
            provider 矩阵（C03）
          </LButton>
        </div>
      </LSection>
    </div>
</template>

<style scoped>

.back-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-bottom: var(--space-3);
}

.hint {
  font-size: var(--fs-sm);
  color: var(--muted);
}

.compare-row {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  margin-top: var(--space-3);
}

.compare-select { width: 240px; }

.delta-up { color: var(--ok); }

.delta-down { color: var(--danger); }
</style>
