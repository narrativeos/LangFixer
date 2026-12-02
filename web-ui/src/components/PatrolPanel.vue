<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { LButton, LCheckbox, LDialog, LEmpty, LInput, LSection, LSelect, LTable, LTag, toast } from '../ui'
import { api } from '../api/client'
import { errMsg } from '../lib/err'
import type { LColumn } from '../ui'

/**
 * 站点巡检（运营台）：数据来自 site-patrol CLI 落下的 patrol/ 文件。
 * 面板只做登记（POST /patrol/sites，写授权与设置写入同口径）+ 只读视图：
 * 看元数据（url / sha / sig / 报告文本），不含也不应含页面正文；
 * 巡检/导出执行入口仍在 CLI（docs/SITE_PATROL.md）。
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

// ── 添加站点（只登记，不抓取；巡检仍由 CLI 发起）──
const addOpen = ref(false)
const adding = ref(false)
const addError = ref('')
const addForm = reactive({
  domain: '',
  shape: 'trs_index',
  scheme: '',
  columns: '',
  article_re: '',
  url_template: '',
  seeds: '',
  id_range: '',
  max_pages: '',
  authorized: false,
  note: '',
})
const shapeOptions = [
  { value: 'trs_index', label: 'trs_index · TRS 列表页（按栏目 index 分页）' },
  { value: 'id_sweep', label: 'id_sweep · ID 扫描（url_template 含 {id}）' },
  { value: 'link_seed', label: 'link_seed · 种子列表页抽一跳链接' },
]
const splitList = (s: string) => s.split(/[,\n]/).map((x) => x.trim()).filter(Boolean)
const idRange = computed(() => splitList(addForm.id_range).map((x) => Number(x)).filter((n) => Number.isFinite(n)))

function openAdd() {
  addError.value = ''
  Object.assign(addForm, {
    domain: '', shape: 'trs_index', scheme: '', columns: '', article_re: '', url_template: '',
    seeds: '', id_range: '', max_pages: '', authorized: false, note: '',
  })
  addOpen.value = true
}

async function submitAdd() {
  addError.value = ''
  const domain = addForm.domain.trim().toLowerCase()
  if (!domain) {
    addError.value = '请填写站点域名'
    return
  }
  adding.value = true
  try {
    await api.patrolAdd({
      domain,
      scheme: addForm.scheme.trim(),
      shape: addForm.shape,
      columns: splitList(addForm.columns),
      article_re: addForm.article_re.trim(),
      url_template: addForm.url_template.trim(),
      seeds: splitList(addForm.seeds),
      id_range: idRange.value,
      max_pages: Number(addForm.max_pages) || 0,
      authorized: addForm.authorized,
      note: addForm.note.trim(),
    })
    addOpen.value = false
    toast(`已登记 ${domain}，用 site-patrol run --domain ${domain} 发起巡检`)
    await load()
  } catch (e) {
    addError.value = errMsg(e)
  } finally {
    adding.value = false
  }
}
</script>

<template>
  <div class="pp">
    <LSection class="pp-card" title="站点巡检" :desc="`登记 ${rows.length} 站 · 巡检执行与导出在 site-patrol CLI（本视图只读）`">
      <template #actions>
        <LButton variant="primary" size="sm" @click="openAdd">添加站点</LButton>
        <LButton variant="ghost" size="sm" :loading="loading" @click="load">刷新</LButton>
      </template>
      <LEmpty v-if="error" :text="error" />
      <LEmpty v-else-if="!loading && !rows.length" text="尚未登记站点：点右上「添加站点」或用 site-patrol add --domain D --authorized 登记" />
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

    <LDialog v-model:visible="addOpen" title="添加巡检站点（仅登记，不抓取）" width="560px">
      <div class="pp-form">
        <label>站点域名 *
          <LInput v-model="addForm.domain" placeholder="如 www.example.com" />
        </label>
        <label>抓取形态 *
          <LSelect :model-value="addForm.shape" :options="shapeOptions" @update:model-value="addForm.shape = String($event)" />
        </label>
        <label v-if="addForm.shape === 'trs_index'">栏目（逗号分隔）
          <LInput v-model="addForm.columns" placeholder="如 news,mtbd" />
        </label>
        <label v-if="addForm.shape === 'id_sweep'">URL 模板（含 {id}） *
          <LInput v-model="addForm.url_template" placeholder="如 www.example.com/show?id={id}" />
        </label>
        <label v-if="addForm.shape === 'id_sweep'">ID 区间（a,b） *
          <LInput v-model="addForm.id_range" placeholder="如 1,500" />
        </label>
        <label v-if="addForm.shape === 'link_seed'">种子列表页（每行一个绝对 URL） *
          <LInput v-model="addForm.seeds" placeholder="https://www.example.com/news/index.html" />
        </label>
        <label>正文链接正则（留空用默认）
          <LInput v-model="addForm.article_re" placeholder="如 /article/\\d+\\.html" />
        </label>
        <label>scheme（留空 = https 失败后自动降 http）
          <LInput v-model="addForm.scheme" placeholder="https | http" />
        </label>
        <label>页数上限（0 = 默认）
          <LInput v-model="addForm.max_pages" placeholder="0" />
        </label>
        <label>备注
          <LInput v-model="addForm.note" placeholder="如：局属网站，人工核查授权" />
        </label>
        <LCheckbox v-model="addForm.authorized" label="已获授权监测（不勾选则巡检与导出均跳过该站）" />
        <LEmpty v-if="addError" :text="addError" />
      </div>
      <template #footer>
        <LButton @click="addOpen = false">取消</LButton>
        <LButton variant="primary" :loading="adding" @click="submitAdd">登记</LButton>
      </template>
    </LDialog>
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
.pp-form {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}
.pp-form label {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--text-dim, inherit);
}
</style>
