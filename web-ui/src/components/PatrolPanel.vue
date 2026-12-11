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
  /** 深度轮（带 --deep 发起）；旧 jobs.json 无此字段 */
  deep?: boolean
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

const shapeLabel: Record<string, string> = {
  trs_index: '列表分页',
  id_sweep: '编号遍历',
  link_seed: '链接抽取',
}
const siteColumns: LColumn<SiteRow>[] = [
  { key: 'domain', label: '站点' },
  { key: 'shape', label: '站点类型', width: '100px' },
  { key: 'authorized', label: '授权', width: '70px' },
  { key: 'pages', label: '检查页数', width: '92px', align: 'right' },
  { key: 'pages_with_sig', label: '带问题页', width: '90px', align: 'right' },
  { key: 'sig_total', label: '疑似错误', width: '84px', align: 'right' },
  { key: 'last_run', label: '上次巡检', width: '150px' },
  { key: 'ops', label: '操作', width: '220px', align: 'right' },
]
const pageColumns: LColumn<PageRow>[] = [
  { key: 'url', label: '网页链接' },
  { key: 'n_sig', label: '问题数', width: '72px', align: 'right' },
  { key: 'sigs', label: '疑似错误（类型｜规则｜原文片段）' },
  { key: 'ops', label: '操作', width: '110px', align: 'right' },
]

// —— 处理建议（逐页现场重抓正文，仅内存展示不落盘，与巡检零正文边界一致）——
interface IssueRow {
  type: string
  rule_id: string | null
  message: string
  original: string
  suggestion: string
  context: string
}
const issuesUrl = ref('')
const issues = ref<IssueRow[]>([])
const issuesLoading = ref(false)
const issuesError = ref('')
// 弹窗而非表下内嵌：明细表很长，内嵌面板会被挤到屏幕外，点了像没反应
const issuesOpen = computed({
  get: () => issuesUrl.value !== '',
  set: (v: boolean) => {
    if (!v) issuesUrl.value = ''
  },
})
const typeLabel: Record<string, string> = {
  spelling: '用字错误',
  punctuation: '标点问题',
  grammar: '语法问题',
  style: '表述问题',
}
async function openIssues(url: string) {
  if (issuesUrl.value === url) {
    issuesUrl.value = ''
    return
  }
  issuesUrl.value = url
  issues.value = []
  issuesError.value = ''
  issuesLoading.value = true
  try {
    const r = await api.patrolPageIssues(selected.value, url)
    issues.value = r.issues ?? []
  } catch (e) {
    issuesError.value = errMsg(e)
  } finally {
    issuesLoading.value = false
  }
}
// 上下文拆成 [前文, 错误原文, 后文]（CLI 用 ⟦⟧ 标记错误处）
function ctxParts(ctx: string): [string, string, string] {
  const a = ctx.indexOf('⟦')
  const b = ctx.indexOf('⟧')
  if (a < 0 || b <= a) return [ctx, '', '']
  return [ctx.slice(0, a), ctx.slice(a + 1, b), ctx.slice(b + 1)]
}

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
  issuesUrl.value = ''
  issues.value = []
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
  authorized: true,
  note: '',
})
const shapeOptions = [
  { value: '', label: '自动探测（推荐）' },
  { value: 'trs_index', label: '列表分页 · TRS 栏目列表页' },
  { value: 'id_sweep', label: '编号遍历 · 按文章编号逐个访问' },
  { value: 'link_seed', label: '链接抽取 · 从列表页提取文章链接' },
]
const splitList = (s: string) => s.split(/[,\n]/).map((x) => x.trim()).filter(Boolean)
const idRange = computed(() => splitList(addForm.id_range).map((x) => Number(x)).filter((n) => Number.isFinite(n)))

function openAdd() {
  addError.value = ''
  adv.value = false
  Object.assign(addForm, {
    domain: '', shape: '', scheme: '', columns: '', article_re: '', url_template: '',
    seeds: '', id_range: '', max_pages: '', authorized: true, note: '',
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
      ? `${shapeLabel.trs_index}（${(s.columns ?? []).length} 个栏目）`
      : s.shape === 'link_seed'
        ? `${shapeLabel.link_seed}（${(s.seeds ?? []).length} 个列表页${s.article_re ? '，已识别正文链接规则' : ''}）`
        : shapeLabel[String(s.shape ?? '')] ?? '已按站点结构自动适配'
    // 探测注记（如「正文疑托管于站外域名，建议改登记…」）必须让运营者看到，否则会以为是工具坏了
    const hint = (r.probe_notes ?? []).find((n) => n.trim())
    toast(
      hint
        ? `已登记 ${domain}（${fitted}）。${hint}`
        : `已登记 ${domain}（${fitted}），点行内「巡检」开始检查`,
    )
    await load()
  } catch (e) {
    const msg = errMsg(e)
    addError.value = msg
    // 撞了重复登记（含 www 前缀等价）：站点其实已在册，刷新列表让真实行立刻现身
    if (msg.includes('已登记')) await load()
  } finally {
    adding.value = false
  }
}

// ── 巡检任务（面板发起：服务端后台拉起 site-patrol，不另实现抓取）──
const jobs = ref<JobRow[]>([])
const selJob = ref('')
const jobLog = ref<string[]>([])
const jobOff = ref(0)
const jobLogEl = ref<HTMLElement | null>(null)
let poll: ReturnType<typeof setInterval> | null = null

const jobStatusTone: Record<string, 'ok' | 'warn' | 'danger' | 'neutral'> = {
  running: 'warn', done: 'ok', failed: 'danger', canceled: 'neutral', interrupted: 'warn',
}
const jobStatusLabel: Record<string, string> = {
  running: '巡检中', done: '完成', failed: '失败', canceled: '已终止', interrupted: '服务重启中断',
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

async function runSite(domain: string, deep = false) {
  try {
    const r = await api.patrolRun(domain, deep)
    toast(deep ? `已开始深度巡检 ${domain}，进度见下方「巡检任务」` : `已开始巡检 ${domain}，进度见下方「巡检任务」`, 'ok')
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

// 深度巡检走行内二次确认（同历史面板删除惯例）：这一轮每页都走服务端
// 完整审校管线，花 LLM 的钱且明显变慢，不能一下点进。
const deepArmed = ref('')
let deepTimer: ReturnType<typeof setTimeout> | null = null
function armDeep(domain: string) {
  if (deepTimer) clearTimeout(deepTimer)
  deepTimer = null
  if (deepArmed.value === domain) {
    deepArmed.value = ''
    void runSite(domain, true)
    return
  }
  deepArmed.value = domain
  toast('深度巡检会逐页调用服务端完整审校（含 LLM 复查），产生模型调用费用且每页约数秒，5 秒内再点一次开始', 'warn')
  deepTimer = setTimeout(() => {
    deepArmed.value = ''
    deepTimer = null
  }, 5000)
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
    <LSection class="pp-card" title="站点巡检" :desc="`已登记 ${rows.length} 个站点 · 巡检在服务器后台运行，这里查看进度和结果`">
      <template #actions>
        <LButton variant="primary" size="sm" @click="openAdd">添加站点</LButton>
        <LButton variant="ghost" size="sm" :loading="loading" @click="load">刷新</LButton>
      </template>
      <LEmpty v-if="error" :text="error" />
      <LEmpty v-else-if="!loading && !rows.length" text="还没有登记站点：点右上角「添加站点」，登记要巡检的网站" />
      <LTable v-else-if="!loading" :columns="siteColumns" :rows="rows" row-key="domain" compact>
        <template #col-domain="{ row }">
          <code>{{ row.domain }}</code>
          <LTag v-if="row.note" tone="neutral" class="pp-tag" :title="row.note">{{ row.note }}</LTag>
        </template>
        <template #col-shape="{ row }">{{ shapeLabel[row.shape] ?? (row.shape || '自动') }}</template>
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
              :title="row.authorized ? '开始一轮巡检，进度见下方「巡检任务」' : '该站点尚未授权监测，不会开始巡检'"
              @click="runSite(row.domain)"
            >巡检</LButton>
            <LButton
              size="sm"
              :variant="deepArmed === row.domain ? 'danger' : 'default'"
              :disabled="!row.authorized || runningDomain(row.domain)"
              :title="'深度检查：逐页走服务端完整审校（规则→模型→LLM 复查），更全但更慢且产生模型费用；点两次确认'"
              @click="armDeep(row.domain)"
            >{{ deepArmed === row.domain ? '确认深度巡检' : '深度巡检' }}</LButton>
            <LButton size="sm" :disabled="!row.patrolled" @click="openSite(row.domain)">明细</LButton>
          </span>
        </template>
      </LTable>
    </LSection>

    <LSection v-if="selected" class="pp-card" :title="`明细 · ${selected}`" :desc="detail ? `上次巡检 ${detail.last_run || '-'} · 已标记修复 ${detail.resolved} 处，若再次出现会重新提醒` : ''">
      <LEmpty v-if="pagesLoading" text="载入中…" />
      <LTable v-else :columns="pageColumns" :rows="pages.filter((p) => p.n_sig > 0)" row-key="url" compact>
        <template #col-url="{ row }"><code class="pp-url">{{ row.url }}</code></template>
        <template #col-sigs="{ row }"><code class="pp-sigs">{{ row.sigs.join(' · ') }}</code></template>
        <template #col-ops="{ row }">
          <LButton size="sm" :title="'现场读取该页正文并生成修改建议（不保存正文）'" @click="openIssues(row.url)">
            {{ issuesUrl === row.url ? '收起建议' : '处理建议' }}
          </LButton>
        </template>
      </LTable>
    </LSection>

    <LDialog v-model:visible="issuesOpen" title="处理建议" width="760px">
      <div class="pp-issues">
        <div class="pp-joblog-head">
          <code class="pp-url">{{ issuesUrl }}</code> · 正文现场读取，不保存在本机
        </div>
        <LEmpty v-if="issuesLoading" text="正在读取页面…" />
        <LEmpty v-else-if="issuesError" :text="issuesError" />
        <LEmpty v-else-if="!issues.length" text="该页当前未发现问题（可能已被修复，可重新巡检验证）" />
        <template v-else>
          <div v-for="(it, i) in issues" :key="i" class="pp-issue">
          <div class="pp-issue-head">
            <LTag tone="warn">{{ typeLabel[it.type] ?? it.type }}</LTag>
            <span class="pp-issue-msg">{{ it.message }}</span>
          </div>
          <div class="pp-issue-fix">
            <template v-if="it.suggestion"><s class="pp-orig">{{ it.original }}</s> <span class="pp-arrow">→</span> <b class="pp-sugg">{{ it.suggestion }}</b></template>
            <template v-else><code>{{ it.original }}</code> <span class="pp-issue-manual">暂无自动建议，请人工确认</span></template>
          </div>
          <div v-if="it.context" class="pp-issue-ctx">
            {{ ctxParts(it.context)[0] }}<mark v-if="ctxParts(it.context)[1]" class="pp-mark">{{ ctxParts(it.context)[1] }}</mark>{{ ctxParts(it.context)[2] }}
          </div>
          </div>
        </template>
      </div>
      <template #footer>
        <LButton variant="primary" @click="issuesOpen = false">关闭</LButton>
      </template>
    </LDialog>

    <LSection v-if="selected" class="pp-card" :title="`最近报告${reportRun ? ' · ' + reportRun : ''}`">
      <LEmpty v-if="reportLoading" text="载入中…" />
      <LEmpty v-else-if="!reportMd" text="暂无报告" />
      <pre v-else class="pp-md">{{ reportMd }}</pre>
    </LSection>

    <LSection class="pp-card" title="巡检任务" desc="点「巡检」后在服务器后台运行，日志逐页实时刷新；也可在这里终止或查看历史">
      <LEmpty v-if="!jobs.length" text="暂无巡检任务：在上表点「巡检」开始一轮检查" />
      <template v-else>
        <LTable :columns="jobColumns" :rows="jobs" row-key="id" compact>
          <template #col-domain="{ row }"><code>{{ row.domain }}</code></template>
          <template #col-status="{ row }">
            <LTag :tone="jobStatusTone[row.status] ?? 'neutral'">{{ jobStatusLabel[row.status] ?? row.status }}</LTag>
            <LTag v-if="row.deep" tone="neutral" title="服务端完整审校（含 LLM 复查）">深度</LTag>
            <span v-if="row.exit_code" class="pp-exit">结束码 {{ row.exit_code }}</span>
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
          {{ adv ? '收起高级' : '高级选项（自动识别不准确时，手动指定网站类型）' }}
        </button>
        <template v-if="adv">
          <label>网站类型
            <LSelect :model-value="addForm.shape" :options="shapeOptions" @update:model-value="addForm.shape = String($event)" />
          </label>
          <label v-if="addForm.shape === 'trs_index'">栏目（逗号分隔）
            <LInput v-model="addForm.columns" placeholder="如 news,mtbd" />
          </label>
          <label v-if="addForm.shape === 'id_sweep'">网址模板（文章编号处写 {id}）
            <LInput v-model="addForm.url_template" placeholder="如 www.example.com/show?id={id}" />
          </label>
          <label v-if="addForm.shape === 'id_sweep'">文章编号范围（如 1,500）
            <LInput v-model="addForm.id_range" placeholder="如 1,500" />
          </label>
          <label v-if="addForm.shape === 'link_seed'">列表页地址（每行一个完整网址）
            <LInput v-model="addForm.seeds" placeholder="https://www.example.com/news/index.html" />
          </label>
          <label>正文链接规则（正则表达式，可留空自动）
            <LInput v-model="addForm.article_re" placeholder="如 /article/\\d+\\.html" />
          </label>
          <label>网址协议（留空 = https 不通时自动改用 http）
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
  /* 长备注不得撑宽站点列挤压其余列：截断省略，全文见悬停提示 */
  max-width: 220px;
  overflow: hidden;
  text-overflow: ellipsis;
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
.pp-issues {
  /* 在弹窗内展示：边框由 dialog 本身承担 */
  padding: 0;
}
.pp-issues .pp-joblog-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.pp-issue {
  padding: var(--space-2) 0;
  border-top: 1px solid var(--border, currentColor);
}
.pp-issue-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.pp-issue-msg {
  font-size: 12px;
  color: var(--text-dim, inherit);
}
.pp-issue-fix {
  margin-top: 4px;
  font-size: 13px;
}
.pp-orig {
  color: var(--text-dim, inherit);
}
.pp-arrow {
  margin: 0 4px;
  color: var(--text-dim, inherit);
}
.pp-sugg {
  color: var(--accent, inherit);
}
.pp-issue-manual {
  font-size: 12px;
  color: var(--text-dim, inherit);
}
.pp-issue-ctx {
  margin-top: 4px;
  font-size: 12px;
  color: var(--text-dim, inherit);
  word-break: break-all;
}
.pp-mark {
  background: var(--accent-soft, inherit);
  color: var(--text, inherit);
  border-radius: 3px;
  padding: 0 2px;
}
</style>
