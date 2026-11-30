<script setup lang="ts">
/**
 * 进化中心 · 端点管理（EVAL_PROVIDERS.md 第二批；画布 N01–N04）。
 *
 * N01 身份分组的端点列表（顶部 LangFixer 本地伪行）；N02 upsert 表单
 * （整表单提交 ⇒ 配置变化即 E6 门与上线态失效）；N03 样例句探测（映射率
 * 预览 + can_go_live 逐条理由）；N04 上下线与删除（被评测报告引用回 409，
 * 后端 error 原文经 errMsg 直出，不吞信息）。
 *
 * 桌面端不随包分发端点运行时：api.providers* 会明确抛「端点管理暂不在
 * 桌面端提供」，这里由 load 的错误态兜住。
 */
import { computed, onMounted, ref, watch } from 'vue'
import {
  LButton,
  LCheckbox,
  LEmpty,
  LInput,
  LSection,
  LSelect,
  LSwitch,
  LTable,
  LTag,
} from '../ui'
import { toast } from '../ui/toast'
import { api } from '../api/client'
import { errMsg } from '../lib/err'
import type { LColumn } from '../ui'
import type {
  CompatLayer,
  ProbeResponse,
  ProviderEndpointView,
  ProviderIdentityView,
  ProviderUpsertRequest,
  ScopeItem,
} from '../types'

const identities = ref<ProviderIdentityView[]>([])
const endpoints = ref<ProviderEndpointView[]>([])
const loading = ref(false)
const error = ref('')

const KIND_LABEL: Record<ProviderIdentityView['kind'], string> = {
  midu: '蜜度',
  fangzheng: '方正',
  custom_rest: '自定义 REST',
}

const SCOPE_ITEMS: { value: ScopeItem; label: string }[] = [
  { value: 'spelling', label: '错别字/字词' },
  { value: 'punctuation', label: '标点' },
  { value: 'grammar', label: '语法/句法' },
  { value: 'style', label: '风格/用词' },
  { value: 'semantic', label: '语义/逻辑' },
]

/** 兼容层预设：与 gec-providers CompatLayer 模板一一对应（以代码为准） */
const COMPAT_OPTIONS = [
  { value: '', label: '不覆盖（用身份模板 / 保持现状）' },
  { value: 'custom', label: '自定义 REST 模板：顶层 issues[] + 字节 span' },
  { value: 'midu', label: '蜜度模板：data.results[] + 字符 offset/length' },
  { value: 'fangzheng', label: '方正模板：data.errors[] + 原句 diff 定位' },
]

function buildCompat(key: string): CompatLayer | undefined {
  switch (key) {
    case 'custom':
      return {
        issues_path: 'issues',
        src_field: 'src',
        ref_field: 'ref',
        type_field: 'type',
        span_field: 'span',
        span_unit: 'bytes',
      }
    case 'midu':
      return {
        issues_path: 'data.results',
        src_field: 'src',
        ref_field: 'ref',
        type_field: 'type',
        start_field: 'start',
        len_field: 'length',
        span_unit: 'chars',
      }
    case 'fangzheng':
      return {
        issues_path: 'data.errors',
        src_field: 'src',
        ref_field: 'ref',
        type_field: 'type',
        original_field: 'original',
        corrected_field: 'corrected',
        span_unit: 'sentence_diff',
      }
    default:
      return undefined
  }
}

/** N01 分组：按身份聚合；引用了未知身份的端点如实单列（不应出现） */
const groups = computed(() => {
  const gs: { identity: ProviderIdentityView | null; endpoints: ProviderEndpointView[] }[] =
    identities.value.map((i) => ({
      identity: i,
      endpoints: endpoints.value.filter((e) => e.identity === i.id),
    }))
  const known = new Set(identities.value.map((i) => i.id))
  const orphan = endpoints.value.filter((e) => !known.has(e.identity))
  if (orphan.length) gs.push({ identity: null, endpoints: orphan })
  return gs.filter((g) => g.endpoints.length > 0)
})

const overview = computed(() => {
  const online = endpoints.value.filter((e) => e.enabled).length
  const gated = endpoints.value.filter((e) => e.gate_passed).length
  return `共 ${endpoints.value.length} 个端点 · ${online} 个在线 · ${gated} 个已过 E6 门 · ${identities.value.length} 个身份`
})

function breakerTone(s: ProviderEndpointView['breaker_state']): 'ok' | 'warn' | 'danger' {
  return s === 'closed' ? 'ok' : s === 'half-open' ? 'warn' : 'danger'
}
function breakerText(s: ProviderEndpointView['breaker_state']): string {
  return s === 'closed' ? '熔断关闭' : s === 'half-open' ? '熔断半开' : '熔断跳闸'
}

const columns: LColumn<ProviderEndpointView>[] = [
  { key: 'endpoint', label: '端点' },
  { key: 'status', label: '状态', width: '210px' },
  { key: 'enabled', label: '上线', width: '72px' },
  { key: 'ops', label: '操作', width: '210px', align: 'right' },
]

async function load() {
  loading.value = true
  error.value = ''
  deleteConfirmId.value = null
  try {
    const v = await api.providersList()
    identities.value = v.identities
    endpoints.value = v.endpoints
  } catch (e) {
    error.value = errMsg(e)
  } finally {
    loading.value = false
  }
}
onMounted(load)

// ─────────────────────────── N02 表单 ───────────────────────────

interface FormState {
  /** null = 新建；否则整表单覆盖该实例 */
  editing: ProviderEndpointView | null
  identity: string
  baseUrl: string
  appId: string
  apiKey: string
  compatChoice: string
  scope: ScopeItem[]
  timeoutSecs: string
  breakerThreshold: string
  breakerCooldown: string
}
const form = ref<FormState | null>(null)
const saving = ref(false)

const formIdentity = computed(() => identities.value.find((i) => i.id === form.value?.identity))
const formTypeMapSize = computed(() => Object.keys(formIdentity.value?.type_map ?? {}).length)

function startNew() {
  probeTarget.value = null
  form.value = {
    editing: null,
    identity: identities.value[0]?.id ?? '',
    baseUrl: '',
    appId: '',
    apiKey: '',
    compatChoice: '',
    scope: SCOPE_ITEMS.map((s) => s.value),
    timeoutSecs: '',
    breakerThreshold: '',
    breakerCooldown: '',
  }
}

function startEdit(row: ProviderEndpointView) {
  probeTarget.value = null
  form.value = {
    editing: row,
    identity: row.identity,
    baseUrl: row.base_url,
    appId: row.app_id,
    apiKey: '',
    compatChoice: '',
    scope: row.scope.items.length ? [...row.scope.items] : SCOPE_ITEMS.map((s) => s.value),
    timeoutSecs: String(row.timeout_secs),
    breakerThreshold: String(row.breaker.threshold),
    breakerCooldown: String(row.breaker.cooldown_secs),
  }
}

/** 范围勾选：按固定顺序增删，保持表单态稳定 */
function toggleScope(item: ScopeItem, on: boolean) {
  const f = form.value
  if (!f) return
  if (on) {
    if (!f.scope.includes(item)) f.scope = SCOPE_ITEMS.map((s) => s.value).filter((v) => v === item || f.scope.includes(v))
  } else {
    f.scope = f.scope.filter((v) => v !== item)
  }
}

// 新建时切换身份：带出默认 base_url；自定义 REST 身份必须显式选兼容层模板，缺省填通用模板
watch(
  () => form.value?.identity,
  (id) => {
    const f = form.value
    if (!f || f.editing) return
    const ident = identities.value.find((i) => i.id === id)
    if (!ident) return
    if (!f.baseUrl && ident.default_base_url) f.baseUrl = ident.default_base_url
    if (ident.kind === 'custom_rest' && f.compatChoice === '') f.compatChoice = 'custom'
  },
)

async function save() {
  const f = form.value
  if (!f) return
  if (!f.identity) {
    toast('先选择身份（N01 没有的话先在服务端补身份）', 'warn')
    return
  }
  const url = f.baseUrl.trim()
  if (!(url.startsWith('http://') || url.startsWith('https://'))) {
    toast('base_url 必须是 http(s):// 开头的完整请求 URL', 'warn')
    return
  }
  const compat = buildCompat(f.compatChoice)
  if (formIdentity.value?.kind === 'custom_rest' && !f.editing && !compat) {
    toast('自定义 REST 身份需显式配置兼容层（issues_path/字段映射）', 'warn')
    return
  }
  const payload: ProviderUpsertRequest = { identity: f.identity, base_url: url }
  if (f.editing) payload.id = f.editing.id
  const appId = f.appId.trim()
  if (appId) payload.app_id = appId
  const key = f.apiKey.trim()
  if (key) payload.api_key = key
  if (compat) payload.compat = compat
  payload.scope = { items: f.scope }
  const t = Number(f.timeoutSecs)
  if (f.timeoutSecs.trim() !== '' && Number.isFinite(t) && t > 0) payload.timeout_secs = Math.round(t)
  const th = Number(f.breakerThreshold)
  const cd = Number(f.breakerCooldown)
  if (
    f.breakerThreshold.trim() !== '' &&
    f.breakerCooldown.trim() !== '' &&
    Number.isFinite(th) &&
    th > 0 &&
    Number.isFinite(cd) &&
    cd > 0
  ) {
    payload.breaker = { threshold: Math.round(th), cooldown_secs: Math.round(cd) }
  }
  saving.value = true
  try {
    const v = await api.providersUpsert(payload)
    toast(
      `已保存端点「${v.id}」：${v.gate_passed ? '仍过 E6 门' : 'E6 门未过，上线前请重新探测'}${
        v.enabled ? ' · 在线' : ' · 已下线'
      }`,
      'ok',
    )
    form.value = null
    await load()
  } catch (e) {
    toast(`保存失败：${errMsg(e)}`, 'danger')
  } finally {
    saving.value = false
  }
}

// ─────────────────────────── N04 上下线 + 删除 ───────────────────────────

const enabledBusy = ref<string | null>(null)
async function toggleEnabled(row: ProviderEndpointView, next: boolean) {
  enabledBusy.value = row.id
  try {
    const v = await api.providersSetEnabled(row.id, next)
    const i = endpoints.value.findIndex((e) => e.id === row.id)
    if (i >= 0) endpoints.value.splice(i, 1, v)
    toast(next ? `端点「${v.id}」已上线` : `端点「${v.id}」已下线`, 'ok')
  } catch (e) {
    // 未过 E6 门被服务端 409 拒：后端原文（含「先用样例句实调探测」指引）直出
    toast(`${next ? '上线' : '下线'}失败：${errMsg(e)}`, 'danger')
    await load()
  } finally {
    enabledBusy.value = null
  }
}

/** 行内两步删除确认（同密钥面板口径，不落弹窗） */
const deleteConfirmId = ref<string | null>(null)
async function doDelete(row: ProviderEndpointView) {
  deleteConfirmId.value = null
  try {
    await api.providersDelete(row.id)
    toast(`已删除端点「${row.id}」`, 'ok')
    if (form.value?.editing?.id === row.id) form.value = null
    if (probeTarget.value?.id === row.id) probeTarget.value = null
    await load()
  } catch (e) {
    // 被评测报告引用回 409：引用清单在后端 error 原文里，不吞
    toast(`删除失败：${errMsg(e)}`, 'danger')
  }
}

// ─────────────────────────── N03 探测 ───────────────────────────

const probeTarget = ref<ProviderEndpointView | null>(null)
const probeResult = ref<ProbeResponse | null>(null)
const probing = ref(false)
/** 样例句默认值：与 gec-providers 测试同款「己→已」错别字句 */
const sampleText = ref('他己经走了')

function openProbe(row: ProviderEndpointView) {
  form.value = null
  probeTarget.value = row
  probeResult.value = null
}

async function runProbe() {
  const target = probeTarget.value
  if (!target) return
  if (!sampleText.value.trim()) {
    toast('先填样例句（探测会拿这句实调端点）', 'warn')
    return
  }
  probing.value = true
  try {
    const r = await api.providersProbe(target.id, sampleText.value)
    probeResult.value = r
    if (r.gate_passed_persisted) {
      toast(`探测通过：「${target.id}」的 E6 门已开，可在列表里上线`, 'ok')
    } else if (!r.can_go_live) {
      toast('探测未通过 E6 门禁：该端点不能上线', 'warn')
    }
    await load()
  } catch (e) {
    toast(`探测失败：${errMsg(e)}`, 'danger')
  } finally {
    probing.value = false
  }
}

const probeRow = computed(() =>
  probeTarget.value ? endpoints.value.find((e) => e.id === probeTarget.value?.id) : undefined,
)
</script>

<template>
  <LSection class="prov-card" title="外部校对端点" :desc="overview">
    <template #actions>
      <LButton variant="ghost" size="sm" :loading="loading" @click="load">刷新</LButton>
      <LButton variant="primary" size="sm" :disabled="!!error" @click="startNew">添加端点</LButton>
    </template>

    <!-- 错误态：带下一步指引（重试），不落弹窗；桌面端在此显示「端点管理暂不在桌面端提供」 -->
    <LEmpty v-if="error" text="端点列表不可用" :hint="error">
      <template #action>
        <LButton @click="load">重试</LButton>
      </template>
    </LEmpty>

    <!-- N01 顶部伪行：内置本地管线，常绿，不可编辑/删除 -->
    <div v-if="!error" class="prov-local">
      <span class="prov-local-name">LangFixer 本地</span>
      <span class="prov-hint">内置检测管线（规则 → 决策 → L3 → LLM），评测臂 <code>current</code></span>
      <span class="prov-local-tags">
        <LTag tone="ok">门禁通过</LTag>
        <LTag tone="ok">熔断关闭</LTag>
        <LTag tone="ok">在线</LTag>
      </span>
    </div>

    <!-- N01 按身份分组 -->
    <template v-if="!error">
      <section v-for="g in groups" :key="g.identity?.id ?? '(未知身份)'" class="prov-group">
        <h3>
          {{ g.identity?.name ?? g.endpoints[0]?.identity ?? '未知身份' }}
          <LTag v-if="g.identity" tone="accent">{{ KIND_LABEL[g.identity.kind] }}</LTag>
          <span class="prov-hint">
            类型映射 {{ Object.keys(g.identity?.type_map ?? {}).length }} 条 · 缺省超时
            {{ g.identity?.timeout_secs ?? '—' }}s · 实例 {{ g.endpoints.length }}
          </span>
        </h3>
        <LTable :columns="columns" :rows="g.endpoints" row-key="id" compact>
          <template #col-endpoint="{ row }">
            <div class="prov-endpoint">
              <code>{{ row.id }}</code>
              <span class="prov-hint">{{ row.base_url }}</span>
            </div>
          </template>
          <template #col-status="{ row }">
            <span class="prov-status">
              <LTag :tone="row.gate_passed ? 'ok' : 'warn'">
                {{ row.gate_passed ? '门禁通过' : '门禁未过' }}
              </LTag>
              <LTag :tone="breakerTone(row.breaker_state)">{{ breakerText(row.breaker_state) }}</LTag>
              <LTag :tone="row.enabled ? 'ok' : 'neutral'">{{ row.enabled ? '在线' : '已下线' }}</LTag>
            </span>
          </template>
          <template #col-enabled="{ row }">
            <!-- E6 语义：未过门禁的端点不能上线——开关直接禁用并说明原因 -->
            <span
              class="prov-switch"
              :title="row.gate_passed ? '' : '未通过门禁的端点不能上线：先用样例句探测（鉴权/超时/未映射类型都会拒）'"
            >
              <LSwitch
                :model-value="row.enabled"
                :disabled="!row.gate_passed || enabledBusy === row.id"
                :aria-label="`端点 ${row.id} 上下线`"
                @update:model-value="(v: boolean) => toggleEnabled(row, v)"
              />
            </span>
          </template>
          <template #col-ops="{ row }">
            <span class="prov-ops">
              <LButton size="sm" variant="ghost" :loading="probing && probeTarget?.id === row.id" @click="openProbe(row)">
                探测
              </LButton>
              <LButton size="sm" variant="ghost" @click="startEdit(row)">编辑</LButton>
              <template v-if="deleteConfirmId === row.id">
                <span class="prov-confirm">删除 {{ row.id }}？</span>
                <LButton variant="danger" size="sm" @click="doDelete(row)">删除</LButton>
                <LButton size="sm" @click="deleteConfirmId = null">取消</LButton>
              </template>
              <LButton v-else size="sm" variant="ghost" @click="deleteConfirmId = row.id">删除</LButton>
            </span>
          </template>
        </LTable>
      </section>

      <LEmpty
        v-if="!loading && groups.length === 0"
        text="还没有外部校对端点"
        hint="点「添加端点」配置第一个实例；内置 LangFixer 本地管线无需配置，始终在线。"
      />
    </template>

    <!-- N02 表单 -->
    <section v-if="form" class="prov-form">
      <h3>{{ form.editing ? `编辑端点 · ${form.editing.id}` : '添加端点' }}</h3>
      <div class="prov-field">
        <label>身份</label>
        <LSelect
          v-model="form.identity"
          :options="identities.map((i) => ({ value: i.id, label: `${i.name}（${i.id}）` }))"
          aria-label="端点身份"
        />
      </div>
      <p class="prov-tip">
        类型映射：该身份当前有 {{ formTypeMapSize }} 条映射；探测返回的原始类型码未命中的会进未映射清单，有未映射即挡 E6 门。
        <template v-if="formTypeMapSize === 0">映射表为空 ⇒ 返回的原始类型码全部计为未映射。</template>
      </p>
      <div class="prov-field">
        <label>接口兼容层</label>
        <LSelect v-model="form.compatChoice" :options="COMPAT_OPTIONS" aria-label="接口兼容层" />
      </div>
      <p v-if="form.editing?.compat" class="prov-tip">
        现有兼容层 <code>issues_path={{ form.editing.compat?.issues_path }}</code>；本项选「不覆盖」即保留。
      </p>
      <div class="prov-field">
        <label>base_url</label>
        <LInput v-model="form.baseUrl" placeholder="https://… 完整请求 URL（POST 目标，含路径）" class="prov-wide" />
      </div>
      <div v-if="formIdentity?.kind === 'midu'" class="prov-field">
        <label>appId</label>
        <LInput
          v-model="form.appId"
          :placeholder="form.editing?.app_id ? '留空 = 保留旧值' : '蜜度 OAuth2 应用 id（非密，随 OAuth 请求发送）'"
          class="prov-wide"
        />
        <LTag v-if="form.editing?.app_id" tone="ok">已设置</LTag>
      </div>
      <div class="prov-field">
        <label>{{ formIdentity?.kind === 'midu' ? 'appSecret' : '密钥' }}</label>
        <LInput
          v-model="form.apiKey"
          :placeholder="
            form.editing?.has_key
              ? '已设置 · 留空 = 不修改'
              : formIdentity?.kind === 'midu'
                ? 'appSecret（与 appId 配对换 token，仅存本地 settings，不下发）'
                : 'API Key（仅存本地 settings，不下发）'
          "
          class="prov-wide"
        />
        <LTag v-if="form.editing?.has_key" tone="ok">已设置</LTag>
      </div>
      <div class="prov-field">
        <label>校对范围</label>
        <span class="prov-scopes">
          <LCheckbox
            v-for="s in SCOPE_ITEMS"
            :key="s.value"
            :model-value="form.scope.includes(s.value)"
            :label="s.label"
            @update:model-value="(v: boolean) => toggleScope(s.value, v)"
          />
        </span>
      </div>
      <div class="prov-field">
        <label>超时（秒）</label>
        <input v-model="form.timeoutSecs" class="l-input prov-num" type="number" min="1" placeholder="30" aria-label="请求超时秒数" />
      </div>
      <div class="prov-field">
        <label>熔断</label>
        <input v-model="form.breakerThreshold" class="l-input prov-num" type="number" min="1" placeholder="3" aria-label="连续失败跳闸阈值" />
        <span class="prov-unit">次连续失败跳闸</span>
        <input v-model="form.breakerCooldown" class="l-input prov-num" type="number" min="1" placeholder="30" aria-label="跳闸冷却秒数" />
        <span class="prov-unit">秒冷却</span>
      </div>
      <p class="prov-tip">保存即整表单提交：配置一变，E6 门禁与上线态同步失效，需重新探测通过后才能上线。</p>
      <div class="prov-form-ops">
        <LButton variant="primary" :loading="saving" @click="save">保存</LButton>
        <LButton variant="ghost" @click="form = null">取消</LButton>
      </div>
    </section>

    <!-- N03 探测卡 -->
    <section v-if="probeTarget" class="prov-probe">
      <div class="prov-probe-head">
        <h3>探测 · {{ probeTarget.id }}</h3>
        <span class="prov-hint">身份 {{ probeTarget.identity }} · 臂 {{ probeRow?.arm_name ?? probeTarget.arm_name }}</span>
        <LButton size="sm" variant="ghost" @click="probeTarget = null">关闭</LButton>
      </div>
      <div class="prov-probe-run">
        <LInput v-model="sampleText" placeholder="样例句（拿这句实调端点，不读写缓存、不进生产熔断）" class="prov-wide" />
        <LButton variant="primary" :loading="probing" @click="runProbe">执行探测</LButton>
      </div>
      <template v-if="probeResult">
        <div class="prov-probe-verdict">
          <LTag :tone="probeResult.ok ? 'ok' : 'danger'">{{ probeResult.ok ? '调用成功' : '调用失败' }}</LTag>
          <LTag :tone="probeResult.can_go_live ? 'ok' : 'warn'">
            {{ probeResult.can_go_live ? '可上线' : '不可上线' }}
          </LTag>
          <LTag v-if="probeResult.gate_passed_persisted" tone="ok">E6 门已持久化</LTag>
          <span class="prov-hint">延迟 {{ probeResult.latency_ms }} ms</span>
        </div>
        <p v-if="probeResult.error" class="prov-probe-error">{{ probeResult.error }}</p>
        <div class="prov-probe-types">
          映射率：共命中 {{ probeResult.types.total }} 条 · exact {{ probeResult.types.exact }} ·
          canonical {{ probeResult.types.canonical }} · 未映射 {{ probeResult.types.unmapped.length }}
        </div>
        <div v-if="probeResult.types.unmapped.length" class="prov-unmapped">
          未映射类型：<code v-for="t in probeResult.types.unmapped" :key="t">{{ t }}</code>
        </div>
        <ul v-if="!probeResult.can_go_live && probeResult.reasons.length" class="prov-reasons">
          <li v-for="(r, i) in probeResult.reasons" :key="i">{{ r }}</li>
        </ul>
        <p v-if="probeResult.can_go_live && !probeResult.gate_passed_persisted" class="prov-tip">
          本次探测通过但未写入门禁（草稿探测不落盘）；保存端点后重探一次即可上线。
        </p>
        <p v-if="probeResult.gate_passed_persisted" class="prov-tip">
          门禁已开：回列表把该端点的上线开关打开即可。
        </p>
        <div v-else-if="!probeResult.can_go_live" class="prov-gate-warn">
          未通过门禁的端点不能上线——列表里的上线开关保持禁用，先解决上面的理由再重探。
        </div>
      </template>
      <p v-else class="prov-tip">填样例句点「执行探测」：鉴权、超时与类型映射都会在这里预览，通过即开 E6 门。</p>
    </section>
  </LSection>
</template>

<style scoped>
.prov-local {
  display: flex;
  gap: var(--space-2);
  align-items: center;
  flex-wrap: wrap;
  padding: var(--space-2) var(--space-3);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  background: var(--surface-2);
}
.prov-local-name {
  font-size: var(--fs-ui);
  font-weight: 600;
  color: var(--text);
}
.prov-local-tags {
  margin-left: auto;
  display: flex;
  gap: var(--space-1);
}
.prov-group {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  margin-top: var(--space-4);
  padding-top: var(--space-4);
  border-top: 1px solid var(--border);
}
.prov-group h3 {
  margin: 0;
  font-size: var(--fs-md);
  color: var(--text);
  display: flex;
  gap: var(--space-2);
  align-items: center;
  flex-wrap: wrap;
}
.prov-hint {
  font-size: var(--fs-sm);
  color: var(--muted);
}
.prov-hint code {
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
  padding: 0 var(--space-1);
}
.prov-endpoint {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.prov-endpoint code {
  font-size: var(--fs-sm);
  word-break: break-all;
}
.prov-status {
  display: flex;
  gap: var(--space-1);
  flex-wrap: wrap;
}
.prov-switch {
  display: inline-flex;
}
.prov-ops {
  display: inline-flex;
  gap: var(--space-1);
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
}
.prov-confirm {
  font-size: var(--fs-xs);
  color: var(--muted);
}
.prov-form,
.prov-probe {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  margin-top: var(--space-4);
  padding-top: var(--space-4);
  border-top: 1px solid var(--border);
}
.prov-form h3,
.prov-probe h3 {
  margin: 0;
  font-size: var(--fs-md);
  color: var(--text);
}
.prov-field {
  display: flex;
  gap: var(--space-2);
  align-items: center;
  flex-wrap: wrap;
}
.prov-field > label {
  width: 88px;
  font-size: var(--fs-sm);
  color: var(--text-2);
  font-weight: 600;
}
.prov-wide {
  flex: 1;
  min-width: 220px;
}
.prov-num {
  width: calc(var(--space-7) * 1.2);
}
.prov-unit {
  font-size: var(--fs-sm);
  color: var(--muted);
}
.prov-scopes {
  display: flex;
  gap: var(--space-3);
  flex-wrap: wrap;
}
.prov-tip {
  margin: 0;
  font-size: var(--fs-sm);
  line-height: var(--lh-body);
  color: var(--muted);
}
.prov-tip code {
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
  padding: 0 var(--space-1);
}
.prov-form-ops {
  display: flex;
  gap: var(--space-2);
}
.prov-probe-head {
  display: flex;
  gap: var(--space-2);
  align-items: center;
}
.prov-probe-head h3 + .prov-hint {
  margin-right: auto;
}
.prov-probe-run {
  display: flex;
  gap: var(--space-2);
  align-items: center;
}
.prov-probe-verdict {
  display: flex;
  gap: var(--space-1);
  align-items: center;
  flex-wrap: wrap;
}
.prov-probe-error {
  margin: 0;
  font-size: var(--fs-sm);
  color: var(--danger-ink);
}
.prov-probe-types {
  font-size: var(--fs-ui);
  color: var(--text);
}
.prov-unmapped {
  display: flex;
  gap: var(--space-1);
  align-items: center;
  flex-wrap: wrap;
  font-size: var(--fs-sm);
  color: var(--muted);
}
.prov-unmapped code {
  background: var(--warn-soft);
  border: 1px solid var(--warn-line);
  border-radius: var(--radius-ctl);
  padding: 0 var(--space-1);
}
.prov-reasons {
  margin: 0;
  padding-left: var(--space-4);
  font-size: var(--fs-sm);
  color: var(--warn-ink);
}
.prov-gate-warn {
  font-size: var(--fs-sm);
  color: var(--warn-ink);
}
</style>
