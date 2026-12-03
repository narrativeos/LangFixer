<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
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
interface JobRow {
  id: string
  domain: string
  status: string
  started_at: string
  finished_at: string | null
  exit_code: number | null
  log_lines: number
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
  { key: 'ops', label: '操作', width: '140px', align: 'right' },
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

onMounted(() => {
  load()
  loadJobs()
})
onBeforeUnmount(() => {
  if (poll) clearInterval(poll)
})

// ── 添加站点（只登记，不抓取；形态缺省由后台 probe 自动适配）──
const addOpen = ref(false)
const adding = ref(false)
const addError = ref('')
const adv = ref(false)
const addForm = reactive({
  domain: '',
  shape: '',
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
  { value: '', label: '自动（探测适配）' },
  { value: 'trs_index', label: 'trs_index · TRS 列表页（按栏目 index 分页）' },
  { value: 'id_sweep', label: 'id_sweep · ID 扫描（url_template 含 {id}）' },
  { value: 'link_seed', label: 'link_seed · 种子列表页抽一跳链接' },
]
const splitList = (s: string) => s.split(/[,\n]/).map((x) => x.trim()).filter(Boolean)
const idRange = computed(() => splitList(addForm.id_range).map((x) => Number(x)).filter((n) => Number.isFinite(n)))

function openAdd() {
  addError.value = ''
  adv.value = false
  Object.assign(addForm, {
    domain: '', shape: '', scheme: '', columns: '', article_re: '', url_template: '',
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
  const body: Parameters<typeof api.patrolAdd>[0] = {
    domain,
    authorized: addForm.authorized,
    note: addForm.note.trim(),
  }
  if (adv.value) {
    Object.assign(body, {
      shape: addForm.shape,
      scheme: addForm.scheme.trim(),
      columns: splitList(addForm.columns),
      article_re: addForm.article_re.trim(),
      url_template: addForm.url_template.trim(),
      seeds: splitList(addForm.seeds),
      id_range: idRange.value,
      max_pages: Number(addForm.max_pages) || 0,
    })
  }
  adding.value = true
  try {
    const r = await api.patrolAdd(body)
    addOpen.value = false
    const s = r.site as { shape?: string; columns?: string[]; seeds?: string[]; article_re?: string }
    const fitted = s.shape === 'trs_index'
      ? `trs_index · ${(s.columns ?? []).length} 柱`
      : s.shape === 'link_seed'
        ? `link_seed · ${(s.seeds ?? []).length} 种子${s.article_re ? ' · 正文正则已判' : ''}`
        : String(s.shape ?? '')
    toast(`已登记 ${domain}（自动适配：${fitted}），点行内「巡检」发起`)
    await load()
  } catch (e) {
    addError.value = errMsg(e)
  } finally {
    adding.value = false
  }
}

// ── 巡检任务（面板发起：api-server 后台 spawn site-patrol CLI，不另实现抓取）──
const jobs = ref<JobRow[]>([])
const selJob = ref('')
const jobLog = ref<string[]>([])
const jobOff = ref(0)
const jobLogEl = ref<HTMLElement | null>(null)
let poll: ReturnType<typeof setInterval> | null = null

const jobStatusTone: Record<string, 'ok' | 'warn' | 'danger' | 'neutral'> = {
  running: 'warn', done: 'ok', failed: 'danger', canceled: 'neutral',
}
const jobStatusLabel: Record<string, string> = {
  running: '巡检中', done: '完成', failed: '失败', canceled: '已终止',
}
const jobColumns: LColumn<JobRow>[] = [
  { key: 'domain', label: '站点', width: '200px' },
  { key: 'status', label: '状态', width: '110px' },
  { key: 'started_at', label: '开始', width: '150px' },
  { key: 'finished_at', label: '结束', width: '150px' },
  { key: 'ops', label: '操作', width: '140px', align: 'right' },
]
const running = computed(() => jobs.value.some((j) => j.status === 'running'))
const runningDomain = (d: string) => jobs.value.some((j) => j.domain === d && j.status === 'running')

async function loadJobs() {
  try {
    jobs.value = (await api.patrolJobs()).jobs
  } catch {
    /* 任务表缺失不阻断站点视图 */
  }
  ensurePoll()
}

function ensurePoll() {
  if (running.value && !poll) poll = setInterval(tick, 2000)
  if (!running.value && poll) {
    clearInterval(poll)
    poll = null
    load() // 任务收尾后刷新站点摘要
    if (selected.value) openSite(selected.value)
  }
}

async function tick() {
  try {
    jobs.value = (await api.patrolJobs()).jobs
  } catch {
    /* 轮询瞬断不中断 */
  }
  if (selJob.value) await pullLog()
  ensurePoll()
}

async function pullLog() {
  try {
    const j = await api.patrolJob(selJob.value, jobOff.value)
    jobLog.value.push(...j.log)
    jobOff.value += j.log.length
    await nextTick()
    if (jobLogEl.value) jobLogEl.value.scrollTop = jobLogEl.value.scrollHeight
  } catch {
    /* 日志增量拉取失败下一轮重试 */
  }
}

async function runSite(domain: string) {
  try {
    const r = await api.patrolRun(domain)
    toast(`已发起 ${domain} 巡检（后台任务 ${r.job_id}）`, 'ok')
    selJob.value = r.job_id
    jobLog.value = []
    jobOff.value = 0
    // 刷新任务列表后由 loadJobs 内部 ensurePoll：刚发起的任务还不在
    // 旧列表里，直接 ensurePoll 会因 running=false 而不启动轮询
    await loadJobs()
    await pullLog()
  } catch (e) {
    toast(errMsg(e), 'danger')
  }
}

async function openJob(id: string) {
  selJob.value = id
  jobLog.value = []
  jobOff.value = 0
  await pullLog()
}

async function cancelJob(id: string) {
  try {
    await api.patrolJobCancel(id)
    toast('已请求终止，待当前页收尾', 'warn')
  } catch (e) {
    toast(errMsg(e), 'danger')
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
          <span class="pp-ops">
            <LButton
              size="sm"
              :disabled="!row.authorized || runningDomain(row.domain)"
              :title="row.authorized ? '后台发起一轮巡检' : '未授权站点不发起巡检（授权口径同 CLI）'"
              @click="runSite(row.domain)"
            >巡检</LButton>
            <LButton size="sm" :disabled="!row.patrolled" @click="openSite(row.domain)">明细</LButton>
          </span>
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

    <LSection class="pp-card" title="巡检任务" desc="面板发起的后台巡检（api-server 后台拉起 site-patrol，同一执行体）；日志为 CLI 实时逐页输出">
      <LEmpty v-if="!jobs.length" text="暂无巡检任务：在站点表点「巡检」发起一轮" />
      <template v-else>
        <LTable :columns="jobColumns" :rows="jobs" row-key="id" compact>
          <template #col-domain="{ row }"><code>{{ row.domain }}</code></template>
          <template #col-status="{ row }">
            <LTag :tone="jobStatusTone[row.status] ?? 'neutral'">{{ jobStatusLabel[row.status] ?? row.status }}</LTag>
            <span v-if="row.exit_code" class="pp-exit">退出码 {{ row.exit_code }}</span>
          </template>
          <template #col-ops="{ row }">
            <span class="pp-ops">
              <LButton size="sm" @click="openJob(row.id)">日志</LButton>
              <LButton v-if="row.status === 'running'" size="sm" variant="danger" @click="cancelJob(row.id)">终止</LButton>
            </span>
          </template>
        </LTable>
        <template v-if="selJob">
          <div class="pp-joblog-head">任务日志 · {{ selJob }}</div>
          <pre ref="jobLogEl" class="pp-md">{{ jobLog.join('\n') || '（暂无输出）' }}</pre>
        </template>
      </template>
    </LSection>

    <LDialog v-model:visible="addOpen" title="添加巡检站点（仅登记，不抓取）" width="560px">
      <div class="pp-form">
        <label>站点域名 *
          <LInput v-model="addForm.domain" placeholder="如 www.example.com" />
        </label>
        <label>备注
          <LInput v-model="addForm.note" placeholder="如：局属网站，人工核查授权" />
        </label>
        <LCheckbox v-model="addForm.authorized" label="已获授权监测（不勾选则巡检与导出均跳过该站）" />
        <button type="button" class="pp-adv-toggle" @click="adv = !adv">
          {{ adv ? '收起高级' : '高级选项（自动判形不满意时，手动指定抓取形态）' }}
        </button>
        <template v-if="adv">
          <label>抓取形态
            <LSelect :model-value="addForm.shape" :options="shapeOptions" @update:model-value="addForm.shape = String($event)" />
          </label>
          <label v-if="addForm.shape === 'trs_index'">栏目（逗号分隔）
            <LInput v-model="addForm.columns" placeholder="如 news,mtbd" />
          </label>
          <label v-if="addForm.shape === 'id_sweep'">URL 模板（含 {id}）
            <LInput v-model="addForm.url_template" placeholder="如 www.example.com/show?id={id}" />
          </label>
          <label v-if="addForm.shape === 'id_sweep'">ID 区间（a,b）
            <LInput v-model="addForm.id_range" placeholder="如 1,500" />
          </label>
          <label v-if="addForm.shape === 'link_seed'">种子列表页（每行一个绝对 URL）
            <LInput v-model="addForm.seeds" placeholder="https://www.example.com/news/index.html" />
          </label>
          <label>正文链接正则（留空用默认/探测）
            <LInput v-model="addForm.article_re" placeholder="如 /article/\\d+\\.html" />
          </label>
          <label>scheme（留空 = https 失败后自动降 http）
            <LInput v-model="addForm.scheme" placeholder="https | http" />
          </label>
          <label>页数上限（0 = 默认）
            <LInput v-model="addForm.max_pages" placeholder="0" />
          </label>
        </template>
        <LEmpty v-if="addError" :text="addError" />
      </div>
      <template #footer>
        <LButton @click="addOpen = false">取消</LButton>
        <LButton variant="primary" :loading="adding" @click="submitAdd">{{ adv ? '登记' : '探测并登记' }}</LButton>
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
.pp-ops {
  display: inline-flex;
  gap: 6px;
}
.pp-exit {
  margin-left: 6px;
  font-size: 12px;
  color: var(--text-dim, inherit);
}
.pp-joblog-head {
  margin: var(--space-3) 0 4px;
  font-size: 12px;
  color: var(--text-dim, inherit);
}
.pp-form {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}
.pp-adv-toggle {
  align-self: flex-start;
  background: none;
  border: none;
  color: var(--accent, inherit);
  font-size: 12px;
  cursor: pointer;
  padding: 0;
}
.pp-form label {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--text-dim, inherit);
}
</style>
