<script setup lang="ts">
/** 厂商评测 tab（V00–V04 · O01–O03）：场景选择 / 已接入列表 / 指引 / 台账 / 回收 / 跑臂。
 *  纯展示接线：状态与动作经父组件压平的 :ctx 注入（绑定对象 = 各 composable 的 ref/函数，
 *  解构后模板内裸名照用）；样式随段搬入本文件 <style scoped>。 */
import { digest8, offlineCols } from '../../lib/evalDisplay'
import { formatWhen } from '../../lib/format'
import { LButton, LCheckbox, LEmpty, LInput, LProgress, LSection, LTable, LTag } from '../../ui'

const props = defineProps<{ ctx: Record<string, any> }>()
const {
  activeTab,
  blockedRow,
  dismissBlocked,
  downloadPackage,
  downloadingPackage,
  dupReminder,
  evalProviderArm,
  exportOfflinePackage,
  forceReingest,
  gotoReport,
  gotoVendorHub,
  job,
  latestReport,
  offlineBusy,
  offlineConfirm,
  offlineFileEl,
  offlineForce,
  offlineIngestBusy,
  offlineIngestTarget,
  offlineLast,
  offlineRunList,
  offlineStats,
  offlineVendor,
  offlineView,
  onOfflineArtifactPicked,
  openEndpointAdmin,
  openIngest,
  providers,
  reexportAsNewBatch,
  rejectNotice,
  runArmFromLedger,
  runIngestedArm,
  running,
  runningOfflineVendor,
  showBlocked,
  vendorCols,
  vendorEvaluable,
  vendorEvaluableCount,
  vendorRows,
  vendorTagTitle,
} = props.ctx

</script>

<template>
    <!-- ══════════════════════ 厂商评测 tab（vendor-eval-scenarios） ══════════════════════ -->
    <div v-show="activeTab === 'offline'">
      <!-- V00 场景选择（hub：这家厂商怎么交卷？A 实调 / B 文件臂） -->
      <div v-if="offlineView === 'hub'" class="scen-hub">
        <div class="eval-banner info" data-id="scen-intro">
          <b>这家厂商怎么交卷？</b>
          <p>
            评测前先分清两种对接方式——<b>场景 A</b>：厂商给 API，LangFixer 逐句实调；<b>场景 B</b>：厂商只收文件，导出任务包、收 Word
            修订/批注回来解析。拿不准就问一句：「能不能逐句调用？」
          </p>
        </div>

        <div class="scen-grid">
          <!-- 场景 A：厂商有 API · 实调臂 -->
          <div class="scen-card a">
            <div class="scen-head">
              <span class="scen-letter">A</span>
              <span class="scen-title">厂商有 API · 已接入</span>
              <LTag tone="accent" title="实调臂：eval_server 逐句 HTTP 调用">实调</LTag>
            </div>
            <p class="scen-desc">
              端点登记进「端点管理」后，评测按句实调厂商接口（按量计费）。报告含端点延迟等实调摘要——「接进来之后」到底多赚多少。
            </p>
            <ol class="scen-steps">
              <li>登记端点：URL / API Key / appId（蜜度 OAuth2 · 方正 · 自定义 REST 三种身份模板）</li>
              <li>E6 探测：样例句实调一次，类型映射 + 响应解析通过才放行</li>
              <li>上线可评：臂名 <code>provider:&lt;身份&gt;[@实例]</code>，首跑禁缓存</li>
            </ol>
            <div class="scen-status">
              <span class="lbl">已接入</span>
              <LTag
                v-for="ep in providers"
                :key="ep.id"
                :tone="vendorEvaluable(ep) ? 'ok' : 'warn'"
                :title="vendorTagTitle(ep)"
              >
                {{ ep.arm_name }}
              </LTag>
              <span class="lbl">{{ providers.length }} 个端点 · {{ vendorEvaluableCount }} 个可评测</span>
            </div>
            <div class="scen-actions">
              <LButton variant="primary" @click="offlineView = 'vendors'">评测已接入厂商</LButton>
              <LButton @click="offlineView = 'guide'">接入新厂商</LButton>
            </div>
          </div>

          <!-- 场景 B：厂商没有 API · 文件臂 -->
          <div class="scen-card b">
            <div class="scen-head">
              <span class="scen-letter">B</span>
              <span class="scen-title">厂商没有 API · 文件交付</span>
              <LTag title="文件臂：零实调，回收物即原始输出">文件臂 · 零实调</LTag>
            </div>
            <p class="scen-desc">
              不提供 API 的审校产品（如 QKCLAW：网页传 .docx，交带修订与批注的 Word）。一条臂不走 HTTP，走四步；回收物即原始输出，之后与在线臂<b>同管道、同报告</b>。
            </p>
            <div class="scen-flow">
              <span class="step">① 导出任务包</span>
              <span class="arr">→</span>
              <span class="step">② 交付厂商</span>
              <span class="arr">→</span>
              <span class="step">③ 回收 .docx</span>
              <span class="arr">→</span>
              <span class="step">④ 解析打分</span>
            </div>
            <p class="hint scen-note">
              task.docx 带样本锚点 + offset 映射封存；解析还原 span，对不上降级段落级并如实标注。
            </p>
            <div class="scen-status">
              <span class="lbl">{{ offlineStats.batches ? '进行中' : '待开始' }}</span>
              <LTag v-if="offlineStats.batches" title="进入文件臂工作台看台账：导出 / 回收 / 跑臂">
                {{ offlineStats.batches }} 个任务包批次 · {{ offlineStats.vendors }} 家已回收（{{
                  offlineStats.proposals
                }}
                提案）
              </LTag>
              <LTag v-else>还没有任务包批次</LTag>
            </div>
            <div class="scen-actions">
              <LButton variant="primary" @click="offlineView = 'ledger'">进入文件臂工作台</LButton>
            </div>
          </div>
        </div>

        <p class="hint scen-note">
          两种场景的报告在「进度与报告」屏汇合——同一打分管道，同表可比；A 附端点实调摘要（延迟），B 附回收质量指标（提案/降级/无署名）。
        </p>
      </div>

      <!-- V01 已接入端点列表（vendors：场景 A 工作台） -->
      <LSection
        v-else-if="offlineView === 'vendors'"
        title="已接入端点（场景 A 工作台）"
        desc="行内「评测」= 切到发起评测 tab，臂已预勾选；端点配置 / 密钥 / 探测在进化中心「端点管理」维护。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>

        <!-- X07 屏内解释横幅（状态列「查看」展开） -->
        <div v-if="blockedRow" class="eval-banner warn" data-id="vendor-blocked">
          <b>{{ blockedRow.ep.arm_name }} 暂不可评测 · {{ blockedRow.statusText }}</b>
          <p>{{ blockedRow.explain }}</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" title="去端点管理核对配置 → 重新探测" @click="offlineView = 'guide'">
              去修复 · 重新探测
            </LButton>
            <LButton size="sm" variant="ghost" @click="dismissBlocked">取消</LButton>
          </div>
          <p class="hint">等不及修复？这家厂商若只收文件，可返回场景选择走场景 B 文件臂先评起来（解析稳定后再回来接 API）。</p>
        </div>

        <LEmpty
          v-if="!providers.length"
          text="还没有接入任何厂商端点"
          hint="场景 A 需要先在进化中心「端点管理」登记端点并通过 E6 探测。看「接入指引」走四步；如果厂商根本不给 API，返回场景选择走文件臂（场景 B）也一样能评。"
        >
          <template #action>
            <LButton variant="primary" @click="offlineView = 'guide'">看接入指引</LButton>
            <LButton variant="ghost" @click="gotoVendorHub">返回场景选择</LButton>
          </template>
        </LEmpty>
        <LTable v-else :columns="vendorCols" :rows="vendorRows" row-key="id" compact>
          <template #col-arm="{ row }">
            <code>{{ row.ep.arm_name }}</code>
            <p class="hint cell-note">{{ row.ep.identity }}{{ row.ep.app_id ? ` · app ${row.ep.app_id}` : '' }}</p>
          </template>
          <template #col-status="{ row }">
            <div class="vendor-status-cell">
              <LTag :tone="row.tone" :title="vendorTagTitle(row.ep)">{{ row.statusText }}</LTag>
              <LButton
                v-if="row.status !== 'ok'"
                variant="ghost"
                size="sm"
                title="看原因与修复入口"
                @click="showBlocked(row.ep)"
              >
                查看
              </LButton>
            </div>
          </template>
          <template #col-fingerprint="{ row }">
            <code>{{ row.ep.fingerprint }}</code>
            <p class="hint cell-note">配置变更即变（缓存键成员）</p>
          </template>
          <template #col-latest="{ row }">
            <LButton
              v-if="row.latestReport"
              variant="ghost"
              size="sm"
              :title="`${row.latestReport.id}（点击查看）`"
              @click="gotoReport(row.latestReport.id)"
            >
              {{ formatWhen(row.latestReport.ts) }}
            </LButton>
            <span v-else class="hint">—</span>
          </template>
          <template #col-ops="{ row }">
            <LButton
              size="sm"
              :disabled="row.status !== 'ok' || running"
              :title="
                row.status === 'ok'
                  ? '切到发起评测 tab：臂已预勾选，勾实调授权后开跑'
                  : `暂不可评测（${row.statusText}），点状态列「查看」看原因`
              "
              @click="evalProviderArm(row.ep.arm_name)"
            >
              评测
            </LButton>
          </template>
        </LTable>
        <div class="vendor-foot">
          <span class="hint">横向比较：多家厂商 / 与本地臂同基准同 gold 指纹并排 → 历史报告 tab「provider 矩阵」。</span>
          <LButton variant="ghost" size="sm" title="跳进化中心 · 端点管理 tab" @click="openEndpointAdmin">
            看端点管理
          </LButton>
        </div>
      </LSection>

      <!-- V02 接入指引（guide：场景 A 四步） -->
      <LSection
        v-else-if="offlineView === 'guide'"
        title="接入一个新厂商（场景 A）"
        desc="四步走完，这家厂商就能作为「实调臂」参加评测。全程在进化中心「端点管理」完成。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>
        <ol class="scen-steps guide-steps">
          <li>
            <b>选身份模板</b> —— 内置三种：蜜度（OAuth2，appSecret 即 Key）/ 方正 / 自定义 REST（兼容层填响应字段路径，字段结构不动）
          </li>
          <li>
            <b>登记端点</b> —— 填请求 URL、API Key、appId（蜜度等 OAuth2 厂商用）、超时与熔断参数；一个身份可开多实例（臂名带
            <code>@实例</code> 后缀）
          </li>
          <li>
            <b>E6 探测</b> —— 发一条样例句实调：HTTP 200 + 业务码成功 + 类型映射可解析 → <code>gate_passed</code> 持久化；不过则按响应体错误定位（鉴权
            / 超时 / 字段路径）
          </li>
          <li>
            <b>上线可评</b> —— 端点 enabled 后，臂 <code>provider:&lt;身份&gt;[@实例]</code> 出现在发起评测表单；新端点首跑禁缓存，同 digest ×
            指纹已跑过给复用提示
          </li>
        </ol>
        <div class="eval-actions">
          <LButton variant="primary" @click="openEndpointAdmin">去端点管理添加</LButton>
          <LButton variant="ghost" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>
        <p class="hint">成本纪律：付费接口按「数据集 digest × 端点配置指纹」记已跑批次；冒烟策略 smoke_then_full 先 24 句试跑再全量。</p>
        <p class="hint">厂商只收文件、不给 API？→ 返回场景选择走场景 B（文件臂），不经过这四步。</p>
      </LSection>

      <!-- O02 交付物回收 -->
      <LSection
        v-if="offlineView === 'ingest'"
        title="回收交付物"
        desc="选厂商回传的批注版 / 修订版 .docx，系统原样封存并解析成统一提案流。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="offlineView = 'ledger'">‹ 返回台账</LButton>
        </div>

        <div v-if="rejectNotice" class="eval-banner warn" data-id="reject-banner">
          <b>回收被拒</b>
          <p>gold 已发新版（digest 不符），拒回收。确认交付物对应旧版，可勾 force 强行回收。</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" @click="forceReingest">force 强行回收</LButton>
            <LButton size="sm" variant="ghost" @click="rejectNotice = false">取消</LButton>
          </div>
        </div>

        <div class="field-row" style="flex-wrap: wrap; gap: 10px; align-items: center">
          <LInput
            v-model="offlineVendor"
            placeholder="回收厂商名（批注署名归因用，缺省 vendor）"
            style="max-width: 260px"
          />
          <LCheckbox
            :model-value="offlineForce"
            label="force（gold 已发新版仍强行回收）"
            @update:model-value="offlineForce = Boolean($event)"
          />
        </div>
        <div class="eval-actions">
          <LButton
            size="sm"
            :loading="offlineIngestBusy"
            :disabled="!offlineIngestTarget"
            title="选厂商回传的 .docx（base64 JSON 上传，原样封存 + 解析落臂缓存）"
            @click="offlineFileEl?.click()"
          >
            选择 .docx 并解析
          </LButton>
          <LButton v-if="offlineLast" size="sm" variant="primary" @click="runIngestedArm(offlineLast.vendor)">
            跑 file:{{ offlineLast.vendor }}
          </LButton>
        </div>
        <p v-if="offlineLast" class="hint">
          上次回收：{{ offlineLast.vendor }} · 提案 {{ offlineLast.n_proposals }} ·
          降级 {{ offlineLast.downgraded }} · 无署名 {{ offlineLast.unattributed }} ·
          锚点窗口 {{ offlineLast.windows }} · 臂 {{ offlineLast.arm }}
        </p>
      </LSection>

      <!-- O03 跑离线臂 -->
      <LSection
        v-else-if="offlineView === 'run'"
        :title="`跑离线臂 file:${runningOfflineVendor || 'vendor'}`"
        desc="与在线臂同一打分管道；离线臂零实调，冒烟策略直接 full。进度自动推进，完成后直接看报告。"
      >
        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="offlineView = 'ledger'">‹ 返回台账</LButton>
        </div>
        <template v-if="job">
          <LProgress :value="job.progress.total ? job.progress.done / job.progress.total : 0" />
          <p class="job-meta">
            {{ job.progress.done }} / {{ job.progress.total }} 句 · 应考配置：file:{{ runningOfflineVendor }}
          </p>
          <p v-if="job.error" class="job-err">{{ job.error }}</p>
        </template>
        <p v-else class="hint">准备发起…</p>
      </LSection>

      <!-- O01 任务包导出与台账（场景 B 工作台） -->
      <LSection
        v-else
        title="离线臂（文件臂）：无 API 厂商回收"
        desc="导出任务包（task.docx）分发厂商 → Word 修订/批注回传 → 此处上传解析 → file:<vendor> 臂打分（零实调，docs/EVAL_PROVIDERS.md §9）"
      >
        <template #actions>
          <LButton
            size="sm"
            :loading="offlineBusy"
            title="用当前选定基准导出 gold 任务包；同批不改，已回收过重导会弹「已跑过」提醒"
            @click="exportOfflinePackage"
          >
            导出任务包（当前基准）
          </LButton>
        </template>

        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="gotoVendorHub">‹ 返回场景选择</LButton>
        </div>

        <div class="eval-banner info" data-id="o01-scen-banner">
          <b>文件臂 · 场景 B：厂商没有 API</b>
          <p>
            导出任务包（task.docx）分发厂商 → Word 修订 / 批注回传 → 此处回收解析 → <code>file:&lt;厂商&gt;</code> 臂打分。零实调，与在线臂同管道、同报告。
          </p>
        </div>

        <div v-if="dupReminder" class="eval-banner warn" data-id="dup-banner">
          <b>已跑过提醒</b>
          <p>该基准 + digest 已回收过。确认要另开一批，勾「重发=新批」再导出；同批不改。</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" @click="reexportAsNewBatch">重发=新批</LButton>
            <LButton size="sm" variant="ghost" @click="dupReminder = false">取消</LButton>
          </div>
        </div>

        <div class="field-row" style="flex-wrap: wrap; gap: 10px; align-items: center">
          <LInput
            v-model="offlineVendor"
            placeholder="回收厂商名（批注署名归因用，缺省 vendor）"
            style="max-width: 260px"
          />
          <LCheckbox
            :model-value="offlineConfirm"
            label="重发=新批（绕过已跑过提醒）"
            @update:model-value="offlineConfirm = Boolean($event)"
          />
          <LCheckbox
            :model-value="offlineForce"
            label="force（gold 已发新版仍强行回收）"
            @update:model-value="offlineForce = Boolean($event)"
          />
        </div>

        <LTable
          v-if="offlineRunList.length"
          :columns="offlineCols"
          :rows="offlineRunList"
          row-key="orun_id"
          compact
        >
          <template #col-orun_id="{ row }">
            <code>{{ row.orun_id }}</code>
            <p class="hint">
              {{ row.benchmark }}{{ row.split ? ` / ${row.split}` : '' }} ·
              digest {{ digest8(row.digest) }}
            </p>
          </template>
          <template #col-vendors="{ row }">
            <div
              v-for="(v, name) in row.vendors"
              :key="name"
              class="field-row"
              style="gap: 8px; flex-wrap: wrap"
            >
              <LTag>file:{{ name }}</LTag>
              <span class="hint">
                提案 {{ v.n_proposals }} · 降级 {{ v.downgraded }} · 无署名 {{ v.unattributed }}
              </span>
              <LButton size="sm" :disabled="running" @click="runArmFromLedger(row, String(name))">
                跑 file:{{ name }}
              </LButton>
            </div>
            <p v-if="!Object.keys(row.vendors).length" class="hint">待回收（右侧选 .docx）</p>
          </template>
          <template #col-ops="{ row }">
            <LButton
              size="sm"
              :disabled="downloadingPackage"
              title="下载该批次 task.docx 交厂商修订/批注（文件名带基准与批次号）"
              @click="downloadPackage(row.orun_id)"
            >
              下载任务包
            </LButton>
            <LButton
              size="sm"
              title="进回收屏：选厂商回传的批注版/修订版 .docx（base64 上传，原样封存 + 解析落臂缓存）"
              @click="openIngest(row.orun_id)"
            >
              回收 .docx
            </LButton>
          </template>
        </LTable>
        <LEmpty
          v-else
          text="尚无离线任务包"
          hint="选基准后点右上「导出任务包」，台账行内「下载任务包」取 task.docx 交厂商（Word 修订/批注交付），再在此回收"
        />
      </LSection>

      <!-- 隐藏文件选择器：挂在 tab 容器层（v-show 常驻），O01/O02 共用 -->
      <input
        ref="offlineFileEl"
        type="file"
        accept=".docx,application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        style="display: none"
        @change="onOfflineArtifactPicked"
      />
    </div>
</template>

<style scoped>

.eval-banner {
  border-radius: var(--radius-md);
  padding: var(--space-3) var(--space-4);
  margin-bottom: var(--space-3);
}

.eval-banner.danger {
  background: var(--danger-soft);
  border: 1px solid var(--danger-line);
}

.eval-banner.warn {
  background: var(--warn-soft);
  border: 1px solid var(--warn-line);
}

.eval-banner.info {
  background: var(--blue-soft);
  border: 1px solid var(--border);
}

.eval-banner.info b {
  color: var(--blue);
}

.eval-banner p b {
  display: inline;
  margin: 0;
  font-size: inherit;
}

.eval-banner b {
  display: block;
  margin-bottom: 4px;
  font-size: var(--fs-md);
}

.eval-banner.danger b {
  color: var(--danger-ink);
}

.eval-banner.warn b {
  color: var(--warn-ink);
}

.eval-banner p {
  margin: 0 0 var(--space-2);
  font-size: var(--fs-sm);
  color: var(--text-2);
  line-height: 1.6;
}

.banner-actions {
  display: flex;
  gap: var(--space-2);
}

.back-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-bottom: var(--space-3);
}

.eval-actions { display: flex; gap: var(--space-2); margin: var(--space-1) 0; }

.field-row {
  display: flex;
  align-items: center;
  gap: var(--space-3);
}

.hint {
  font-size: var(--fs-sm);
  color: var(--muted);
}

.job-meta {
  margin: var(--space-2) 0 0;
  font-size: var(--fs-ui);
}

.job-err {
  color: var(--danger);
  font-size: var(--fs-ui);
  margin: var(--space-1) 0 0;
  word-break: break-all;
}

.scen-hub { display: grid; gap: var(--space-3); }

.scen-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap: var(--space-3); align-items: start; }

.scen-card { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius-md); padding: var(--space-4); display: flex; flex-direction: column; gap: var(--space-2); }

.scen-card.a { border-top: 3px solid var(--primary); }

.scen-card.b { border-top: 3px solid var(--violet); }

.scen-head { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; }

.scen-letter { display: inline-flex; align-items: center; justify-content: center; width: 26px; height: 26px; border-radius: var(--radius-ctl); font-weight: 700; }

.scen-card.a .scen-letter { background: var(--primary-soft); color: var(--primary); }

.scen-card.b .scen-letter { background: var(--violet-soft); color: var(--violet); }

.scen-title { font-weight: 700; }

.scen-desc { margin: 0; font-size: var(--fs-sm); color: var(--text-2); line-height: 1.7; }

.scen-steps { margin: 0; padding-left: 18px; font-size: var(--fs-sm); color: var(--text-2); line-height: 1.8; }

.scen-steps code { font-size: var(--fs-sm); }

.scen-flow { display: flex; align-items: center; gap: var(--space-1); flex-wrap: wrap; font-size: var(--fs-sm); }

.scen-flow .step { background: var(--violet-soft); color: var(--violet); border-radius: var(--radius-ctl); padding: 2px 8px; white-space: nowrap; }

.scen-flow .arr { color: var(--muted); }

.scen-note { margin: 0; }

.scen-status { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; padding: var(--space-2); background: var(--surface-2); border-radius: var(--radius-ctl); }

.scen-status .lbl { font-size: var(--fs-sm); color: var(--muted); }

.scen-actions { display: flex; gap: var(--space-2); margin-top: auto; padding-top: var(--space-2); }

.guide-steps { margin-bottom: var(--space-3); }

.vendor-status-cell { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }

.cell-note { margin: 2px 0 0; }

.vendor-foot { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); flex-wrap: wrap; margin-top: var(--space-2); }
</style>
