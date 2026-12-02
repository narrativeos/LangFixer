<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { LButton, LEmpty, LSection, LTable, LTag } from '../ui'
import { api } from '../api/client'
import { errMsg } from '../lib/err'
import type { LColumn } from '../ui'

/**
 * 站点巡检（运营台，只读视图）：数据来自 site-patrol CLI 落下的 patrol/ 文件。
 * 这里只看元数据（url / sha / sig / 报告文本），不含也不应含页面正文；
 * 巡检/导出执行入口仍在 CLI（docs/SITE_PATROL.md），产品化发起任务属后续迭代。
 */
interface SiteRow {
  domain: string
  shape: string
  authorized: boolean
  note: string
  patrolled: boolean
  pages: number
  pages_with_sig: number
  sig_total: number
  resolved: number
  last_run: string
}
interface PageRow {
  url: string
  n_sig: number
  sigs: string[]
  sha: string
}

const rows = ref<SiteRow[]>([])
const error = ref('')
const loading = ref(true)
const selected = ref('')
const detail = ref<{ last_run: string; resolved: number } | null>(null)
const pages = ref<PageRow[]>([])
const pagesLoading = ref(false)
const reportRun = ref('')
const reportMd = ref('')
const reportLoading = ref(false)

const siteColumns: LColumn<SiteRow>[] = [
  { key: 'domain', label: '站点' },
  { key: 'shape', label: '形', width: '92px' },
  { key: 'authorized', label: '授权', width: '70px' },
  { key: 'pages', label: '页', width: '64px', align: 'right' },
  { key: 'pages_with_sig', label: '带sig页', width: '76px', align: 'right' },
  { key: 'sig_total', label: 'sig', width: '60px', align: 'right' },
  { key: 'last_run', label: '上次巡检', width: '150px' },
  { key: 'ops', label: '操作', width: '90px', align: 'right' },
]
const pageColumns: LColumn<PageRow>[] = [
  { key: 'url', label: 'URL' },
  { key: 'n_sig', label: 'sig', width: '56px', align: 'right' },
  { key: 'sigs', label: '签名（type|rule|原文片段）' },
]

async function load() {
  loading.value = true
  error.value = ''
  try {
    const r = await api.patrolSites()
    rows.value = r.sites.map((x) => ({
      domain: x.site.domain,
      shape: x.site.shape,
      authorized: x.site.authorized === true,
      note: x.site.note ?? '',
      patrolled: x.summary.patrolled,
      pages: x.summary.pages,
      pages_with_sig: x.summary.pages_with_sig,
      sig_total: x.summary.sig_total,
      resolved: x.summary.resolved,
      last_run: x.summary.last_run,
    }))
  } catch (e) {
    error.value = errMsg(e)
  } finally {
    loading.value = false
  }
}

async function openSite(domain: string) {
  selected.value = domain
  pages.value = []
  detail.value = null
  reportMd.value = ''
  reportRun.value = ''
  pagesLoading.value = true
  try {
    const s = await api.patrolState(domain)
    pages.value = s.pages
    detail.value = { last_run: s.last_run ?? '', resolved: s.resolved.length }
  } catch (e) {
    error.value = errMsg(e)
  } finally {
    pagesLoading.value = false
  }
  reportLoading.value = true
  try {
    const rs = await api.patrolReports()
    if (rs.reports.length) {
      const r = await api.patrolReport(rs.reports[0].run)
      reportRun.value = r.run
      reportMd.value = r.md
    }
  } catch {
    /* 报告缺失不阻断页面明细 */
  } finally {
    reportLoading.value = false
  }
}

onMounted(load)
</script>

<template>
  <div class="pp">
    <LSection class="pp-card" title="站点巡检" :desc="`登记 ${rows.length} 站 · 巡检执行与导出在 site-patrol CLI（本视图只读）`">
      <template #actions>
        <LButton variant="ghost" size="sm" :loading="loading" @click="load">刷新</LButton>
      </template>
      <LEmpty v-if="error" :text="error" />
      <LEmpty v-else-if="!loading && !rows.length" text="尚未登记站点：用 site-patrol add --domain D --authorized 登记" />
      <LTable v-else-if="!loading" :columns="siteColumns" :rows="rows" row-key="domain" compact>
        <template #col-domain="{ row }">
          <code>{{ row.domain }}</code>
          <LTag v-if="row.note" tone="neutral" class="pp-tag">{{ row.note }}</LTag>
        </template>
        <template #col-authorized="{ row }">
          <LTag :tone="row.authorized ? 'ok' : 'warn'">{{ row.authorized ? '已授权' : '未授权' }}</LTag>
        </template>
        <template #col-last_run="{ row }">
          <span v-if="row.patrolled">{{ row.last_run }}</span>
          <LTag v-else tone="warn">未巡检</LTag>
        </template>
        <template #col-ops="{ row }">
          <LButton size="sm" :disabled="!row.patrolled" @click="openSite(row.domain)">明细</LButton>
        </template>
      </LTable>
    </LSection>

    <LSection v-if="selected" class="pp-card" :title="`明细 · ${selected}`" :desc="detail ? `上次巡检 ${detail.last_run || '-'} · 已修复待回归观察 ${detail.resolved}` : ''">
      <LEmpty v-if="pagesLoading" text="载入中…" />
      <LTable v-else :columns="pageColumns" :rows="pages.filter((p) => p.n_sig > 0)" row-key="url" compact>
        <template #col-url="{ row }"><code class="pp-url">{{ row.url }}</code></template>
        <template #col-sigs="{ row }"><code class="pp-sigs">{{ row.sigs.join(' · ') }}</code></template>
      </LTable>
    </LSection>

    <LSection v-if="selected" class="pp-card" :title="`最近报告${reportRun ? ' · ' + reportRun : ''}`">
      <LEmpty v-if="reportLoading" text="载入中…" />
      <LEmpty v-else-if="!reportMd" text="暂无报告" />
      <pre v-else class="pp-md">{{ reportMd }}</pre>
    </LSection>
  </div>
</template>

<style scoped>
.pp {
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}
.pp-url {
  word-break: break-all;
}
.pp-sigs {
  display: block;
  max-height: 3.2em;
  overflow: hidden;
  word-break: break-all;
}
.pp-md {
  max-height: 420px;
  overflow: auto;
  white-space: pre-wrap;
  font: var(--font-mono, monospace);
  font-size: 12px;
  line-height: 1.55;
  background: var(--surface, inherit);
  padding: var(--space-3);
  border-radius: 6px;
}
.pp-tag {
  margin-left: 6px;
}
</style>
