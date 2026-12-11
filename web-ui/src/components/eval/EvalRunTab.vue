<script setup lang="ts">
/** 发起评测 tab（E00–E03）：自定义表单 / 一键默认评测 / 任务进度 / 评测报告 / 最近报告。
 *  纯展示接线：状态与动作经父组件压平的 :ctx 注入（绑定对象 = 各 composable 的 ref/函数，
 *  解构后模板内裸名照用）；样式随段搬入本文件 <style scoped>。 */
import { SMOKE_POLICY_OPTIONS } from '../../composables/useProviderArms'
import { BENCHMARK_OPTIONS, MODE_OPTIONS, armLabel, funnelCumCols, jobStatusLabel, jobStatusTone, layerCols, layerOnFlag, reportLabel } from '../../lib/evalDisplay'
import { fmtNum, formatWhen, pct } from '../../lib/format'
import { LButton, LCheckbox, LProgress, LSection, LSegmented, LSelect, LTable, LTag } from '../../ui'

const props = defineProps<{ ctx: Record<string, any> }>()
const {
  ablDecision,
  ablKnowledge,
  ablL3,
  activeTab,
  armSelectOptions,
  asStr,
  cancelVendorEntry,
  currentBm,
  digestVerdict,
  evalAdvanced,
  form,
  gotoReportsList,
  job,
  latestReport,
  latestVerdict,
  layerRows,
  offlineReportNote,
  openCustomForm,
  openLatestReport,
  providerApproved,
  providerReportNote,
  providerReuseHint,
  providerSel,
  providers,
  report,
  reportDesc,
  reportDigest,
  resetToStart,
  running,
  setSplit,
  setSubset,
  smokePolicy,
  splitOptions,
  startCompareFromReport,
  startDefaultRun,
  startRun,
  toggleProviderArm,
  vendorEntry,
} = props.ctx

</script>

<template>
    <!-- ══════════════════════ 发起评测 tab ══════════════════════ -->
    <div v-show="activeTab === 'eval'">
      <!-- E03 评测报告（report 存在时优先） -->
      <LSection v-if="report" :title="`报告：${reportLabel(report)}`" :desc="reportDesc">
        <template #actions>
          <LTag v-if="report.ablation">
            消融 {{ Object.entries(report.ablation).filter(([, v]) => v === false).map(([k]) => k).join('+') }}
          </LTag>
          <LTag v-if="report.dataset?.provider_contamination === 'possible'" tone="warn">
            污染不可排除
          </LTag>
          <LTag v-if="report.provider_gaps?.count" tone="warn">缺口 {{ report.provider_gaps.count }} 句</LTag>
          <LTag v-if="report.smoke_only" title="这份报告只跑了冒烟子集（未跑全量）">仅冒烟</LTag>
        </template>

        <div class="back-row">
          <LButton variant="ghost" size="sm" @click="resetToStart">‹ 返回发起评测</LButton>
        </div>

        <div class="digest">
          <div class="digest-head">
            <b>这份报告在说什么</b>
            <LTag
              v-if="digestVerdict"
              :tone="digestVerdict.tone"
              title="按「一字不差改对率」粗分：≥80% 不错 / ≥50% 一般 / 以下需调优（仅口头参考；正式结论看 Fβ 趋势与 A/B 对比）"
            >
              {{ digestVerdict.text }}
            </LTag>
          </div>
          <p v-for="(line, i) in reportDigest" :key="i" class="digest-line">{{ line }}</p>
        </div>

        <!-- V04 场景注记：A 实调摘要 / B 回收质量（只用报告与台账现有字段） -->
        <div v-if="providerReportNote" class="digest">
          <div class="digest-head">
            <b>外部端点实调摘要</b>
            <LTag tone="accent" title="场景 A：厂商给 API，逐句实调">场景 A · 实调</LTag>
          </div>
          <p class="digest-line">
            本报告来自端点 {{ providerReportNote.identity }} 实调（臂 {{ providerReportNote.armName }}）。{{
              providerReportNote.latency
            }}
          </p>
        </div>
        <div v-else-if="offlineReportNote" class="digest">
          <div class="digest-head">
            <b>文件臂 · 回收质量</b>
            <LTag title="场景 B：厂商只收文件，零实调">场景 B · 文件臂</LTag>
          </div>
          <p class="digest-line">
            本报告给 {{ offlineReportNote.vendor }} 的文件臂打分。台账显示本批回收：提案
            {{ offlineReportNote.n_proposals }} 条 · 段落级降级 {{ offlineReportNote.downgraded }} · 无署名
            {{ offlineReportNote.unattributed }}——降级与无署名越多，归因越粗。
          </p>
        </div>

        <div class="overall-row">
          <div class="metric" title="综合分 0~1（越高越好）：兼顾「改得多」和「改得准」；β 越小越看重准"><span class="k">F{{ report.beta }}（严格）</span><span class="v">{{ report.overall.f_beta?.toFixed(3) }}</span></div>
          <div class="metric" title="系统改出来的内容里，和标准答案完全一致的比例——越低说明「瞎改」越多"><span class="k">P（严格）</span><span class="v">{{ report.overall.p_strict?.toFixed(3) }}</span></div>
          <div class="metric" title="标准答案里的修改，被系统一字不差改对的比例——即「全对率」"><span class="k">R（严格）</span><span class="v">{{ report.overall.r_strict?.toFixed(3) }}</span></div>
          <div class="metric" title="宽口径召回：位置沾边就算命中（含部分改对）"><span class="k">R（重叠）</span><span class="v">{{ report.overall.r_overlap?.toFixed(3) }}</span></div>
          <div class="metric" title="标准答案没错、系统却多改出来的处数（误报，宽口径）"><span class="k">FP（重叠）</span><span class="v">{{ report.overall.fp_overlap }}</span></div>
          <div class="metric" title="以「整句」为单位：这句话被改好到什么程度的综合分"><span class="k">句级门控 F1</span><span class="v">{{ report.overall.gate.f1?.toFixed(3) }}</span></div>
          <div v-if="report.funnel" class="metric" title="有多少比例的句子最终惊动了大模型（其余句子规则 / 知识层就解决了，成本更低）"><span class="k">LLM 触达</span><span class="v">{{ pct(report.funnel.llm_reach) }}</span></div>
          <div v-if="report.funnel?.llm_calls != null" class="metric" title="大模型调用总次数与每百句平均（成本参考）"><span class="k">LLM 调用</span><span class="v">{{ report.funnel.llm_calls }} 次（{{ report.funnel.llm_calls_per_100 }} / 百句）</span></div>
          <div v-if="report.provider?.latency_ms_p95 != null" class="metric" title="外部端点调用的 95 分位延迟"><span class="k">端点 p95</span><span class="v">{{ report.provider.latency_ms_p95 }}ms</span></div>
        </div>

        <h4 class="sec-t" title="每一处标准答案的修改，按级联序归给「最先改对它」的那一层——召回份额 = 该层的功劳占比">
          层级归因（召回份额 = 该层「最先改对」的修改占比）
        </h4>
        <LTable :columns="layerCols" :rows="layerRows" row-key="name" compact>
          <template #col-p_strict="{ row }">{{ fmtNum(row.p_strict) }}</template>
          <template #col-r_strict="{ row }">{{ fmtNum(row.r_strict) }}</template>
          <template #col-f_beta="{ row }"><b>{{ fmtNum(row.f_beta) }}</b></template>
          <template #col-recall_share="{ row }">{{ pct(row.recall_share) }}</template>
          <template #col-gate="{ row }">{{ fmtNum(row.gate.f1) }}</template>
        </LTable>

        <template v-if="report.funnel && report.funnel.cumulative.length">
          <h4
            class="sec-t"
            title="级联视角：规则先改 → 改不动的交给下一层；此表看「到某一层为止累计改对多少」"
          >
            漏斗（到每一层为止的累计解决率；LLM 触达率 {{ pct(report.funnel.llm_reach) }}，平均 {{ report.funnel.avg_llm_ms }}ms）
          </h4>
          <LTable :columns="funnelCumCols" :rows="report.funnel.cumulative" compact>
            <template #col-rate="{ row }">{{ pct(row.rate) }}</template>
          </LTable>
        </template>

        <div class="eval-actions report-actions">
          <LButton variant="ghost" @click="resetToStart">再考一次</LButton>
          <LButton @click="gotoReportsList">查看历史报告</LButton>
          <LButton @click="startCompareFromReport">发起 A/B 对比</LButton>
        </div>
      </LSection>

      <!-- X02 评测失败（job error 且无报告） -->
      <LSection
        v-else-if="job && job.status === 'error'"
        title="评测失败"
        desc="点「重试」按当前表单重跑，或返回发起页调整配置。"
      >
        <div class="eval-banner danger" data-id="job-err">
          <b>评测失败</b>
          <p>{{ job.error || '评测失败' }}</p>
          <div class="banner-actions">
            <LButton size="sm" variant="primary" :loading="running" @click="startRun">重试</LButton>
            <LButton size="sm" variant="ghost" @click="job = null">返回发起</LButton>
          </div>
        </div>
      </LSection>

      <!-- E02 任务进度（job 存在且无报告 / 非错误） -->
      <LSection v-else-if="job" title="任务进度">
        <template #actions>
          <LTag :tone="jobStatusTone(job.status)">{{ jobStatusLabel(job.status) }}</LTag>
        </template>
        <LProgress :value="job.progress.total ? job.progress.done / job.progress.total : 0" />
        <p class="job-meta">
          {{ job.progress.done }} / {{ job.progress.total }} 句
          <template v-if="job.progress.phase">
            · {{ job.progress.phase === 'smoke' ? '冒烟阶段' : '全量阶段' }}
          </template>
          <template v-if="job.config">
            · 应考配置：{{ armLabel(job.config.provider?.arm_name ?? job.config.llm_model_id ?? '当前设置') }}
            <template v-if="job.config.provider">
              · 指纹 {{ job.config.provider.fingerprint }}
            </template>
            · 决策层{{ layerOnFlag(job.config.decision_enabled) }} · L3 层{{ layerOnFlag(job.config.l3_enabled) }}
          </template>
        </p>
        <p v-if="job.error" class="job-err">{{ job.error }}</p>
        <p v-if="job.warnings?.length" class="job-err">{{ job.warnings.join('；') }}</p>
      </LSection>

      <!-- E01 自定义评测表单（渐进披露） -->
      <LSection
        v-else-if="evalAdvanced"
        title="自定义评测"
        desc="改完点「开始评测」；不确定的项保持默认即可，悬停标签看解释。"
      >
        <div class="back-row">
          <LButton
            v-if="vendorEntry"
            variant="ghost"
            size="sm"
            title="放弃本次厂商臂预勾选，回到厂商列表"
            @click="cancelVendorEntry"
            >‹ 取消，返回厂商列表</LButton
          >
          <LButton variant="ghost" size="sm" @click="evalAdvanced = false">‹ 返回发起评测</LButton>
        </div>

        <div class="field">
          <label
            class="field-label"
            title="用哪套标准试题来考纠错系统。MuCGEC / CSCD 是中文纠错常用基准集；名字里的 F0.5 / F1 是计分口径——β 越小越看重「改得准」而非「改得多」"
            >基准</label
          >
          <LSelect
            class="field-select"
            :model-value="form.benchmark"
            :options="BENCHMARK_OPTIONS"
            @update:model-value="form.benchmark = asStr($event)"
          />
        </div>
        <div v-if="currentBm.splits.length > 1" class="field">
          <label class="field-label" title="同一基准下的不同分卷（如法律 / 医疗领域）；不确定就保持「全部」">子集</label>
          <LSelect
            class="field-select"
            :model-value="form.split ?? ''"
            :options="splitOptions"
            @update:model-value="setSplit"
          />
        </div>
        <div class="field">
          <label class="field-label" title="先少测一部分快速出结果（冒烟）；留空 = 全部测完，更准但更慢">句数（空 = 全量）</label>
          <input
            class="l-input field-select"
            type="number"
            min="0"
            max="100000"
            step="100"
            placeholder="全量"
            :value="form.subset ?? ''"
            @input="setSubset"
          />
        </div>
        <div class="field">
          <label class="field-label" title="用哪套配置应考：「当前设置」= 你正在用的纠错配置；选其他模型 = 换成它再考一次，用来对比">纠错模型臂</label>
          <LSelect
            class="field-select"
            :model-value="form.arm ?? ''"
            :options="armSelectOptions"
            @update:model-value="form.arm = asStr($event)"
          />
        </div>
        <div class="field">
          <span class="field-label" title="先拿少量句子试跑，通过再全量（省时间与钱）；同批次内锁定，改策略 = 新批次">冒烟策略（同批次锁定；改策略 = 新批次）</span>
          <LSegmented v-model="smokePolicy" :options="SMOKE_POLICY_OPTIONS" :disabled="running" />
        </div>
        <div class="field">
          <span class="field-label">外部端点臂（provider；多选 = 同批多臂串行）</span>
          <p v-if="!providers.length" class="hint">暂无外部端点（可在进化中心 →「端点管理」添加）</p>
          <div v-else class="field-row" style="flex-wrap: wrap; gap: 6px">
            <LCheckbox
              v-for="ep in providers"
              :key="ep.id"
              :model-value="providerSel.includes(ep.arm_name)"
              :disabled="!ep.enabled || running"
              :label="ep.enabled ? ep.arm_name : `${ep.arm_name}（已下线）`"
              @update:model-value="toggleProviderArm(ep.arm_name, Boolean($event))"
            />
          </div>
          <p v-if="providerReuseHint" class="hint">{{ providerReuseHint }}</p>
        </div>
        <div class="field">
          <span class="field-label">模式</span>
          <LSegmented
            :model-value="form.mode ?? 'funnel'"
            :options="MODE_OPTIONS"
            @update:model-value="form.mode = $event"
          />
          <p class="hint">
            漏斗 = 真实使用路径（规则先行，LLM 只兜底疑难句，省钱）；能力 = 每句强制过 LLM（测能力上限，更贵）。
          </p>
        </div>
        <div class="field">
          <span class="field-label" title="把某一层关掉再考一次，分数掉多少 = 这层平时干了多少活">消融（临时关闭某层，测边际贡献）</span>
          <div class="field-row">
            <LCheckbox v-model="ablDecision" label="关闭决策层" />
            <LCheckbox v-model="ablL3" label="关闭 L3 层" />
            <LCheckbox v-model="ablKnowledge" label="关闭知识层" />
          </div>
          <p class="hint">把某一层关掉再考一次，分数掉多少 = 这层平时干了多少活。</p>
        </div>
        <div class="field-row">
          <LCheckbox
            :model-value="form.fresh === true"
            label="忽略缓存，全部重算（fresh）"
            title="不复用上次的逐句结果、全部重新计算——改了配置后想确保是新结果时用"
            @update:model-value="form.fresh = Boolean($event)"
          />
        </div>
        <div v-if="providerSel.length" class="field-row">
          <LCheckbox
            :model-value="providerApproved"
            label="授权：本批实调外部端点（外部服务，按量计费）"
            :disabled="providerApproved || running"
            @update:model-value="providerApproved = Boolean($event)"
          />
          <LTag v-if="providerApproved" tone="ok">已批准</LTag>
        </div>

        <div class="eval-actions">
          <LButton
            variant="primary"
            :loading="running"
            :disabled="providerSel.length > 0 && !providerApproved"
            :title="
              providerSel.length > 0 && !providerApproved
                ? '含外部端点臂：需先勾选实调授权'
                : undefined
            "
            @click="startRun"
          >
            {{ running ? '评测中…' : '开始评测' }}
          </LButton>
          <LButton variant="ghost" @click="evalAdvanced = false">收起</LButton>
        </div>
      </LSection>

      <!-- E00 发起评测 · 默认视图（入口） -->
      <div v-else>
        <LSection
          title="发起评测"
          desc="检测 → 反思 → 训练 → 测试 闭环的「测试」环节（反思 / 训练 / 贡献与轮次在进化中心）"
        >
          <p class="hint first-hint">
            第一次用？点「一键默认评测」即可——系统拿 200 句常用基准题自动考一遍，
            几分钟后出报告，报告顶部有白话解读。
          </p>
          <div class="eval-actions">
            <LButton
              variant="primary"
              :loading="running"
              :disabled="running"
              title="以默认参数跑一次：MuCGEC dev · 当前设置 · 漏斗模式 · 200 句（首次使用推荐）"
              @click="startDefaultRun"
            >
              {{ running ? '评测中…' : '一键默认评测' }}
            </LButton>
            <LButton variant="ghost" :disabled="running" @click="openCustomForm">
              自定义评测（臂 / 模式 / 消融 / 端点…）
            </LButton>
          </div>
        </LSection>

        <LSection v-if="latestReport" title="最近报告" desc="最近一次评测的速览；点报告名看完整成绩。">
          <div class="latest-row">
            <LButton
              variant="ghost"
              size="sm"
              :title="`${latestReport.id}（点击查看）`"
              @click="openLatestReport"
            >
              {{ reportLabel(latestReport) }}
            </LButton>
            <LTag
              v-if="latestVerdict"
              :tone="latestVerdict.tone"
              title="按「一字不差改对率」粗分：≥80% 不错（仅口头参考）"
            >
              {{ latestVerdict.text }}
            </LTag>
            <span class="hint">{{ formatWhen(latestReport.ts) }}</span>
          </div>
        </LSection>
      </div>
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

.latest-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-wrap: wrap;
}

.report-actions {
  margin-top: var(--space-4);
}

.eval-actions { display: flex; gap: var(--space-2); margin: var(--space-1) 0; }

.field { margin-bottom: var(--space-3); }

.field-label {
  display: block;
  margin-bottom: var(--space-1);
  font-size: var(--fs-sm);
  color: var(--muted);
}

.field-select { width: 100%; }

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

.overall-row {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-3);
  margin-bottom: var(--space-3);
}

.metric {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: var(--space-2) var(--space-4);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
  min-width: 90px;
}

.metric .k {
  font-size: var(--fs-sm);
  color: var(--muted);
}

.metric .v {
  font-size: var(--fs-xl);
  font-weight: 700;
}

.sec-t {
  margin: var(--space-4) 0 var(--space-2);
  font-size: var(--fs-md);
}

.digest {
  padding: var(--space-3);
  margin-bottom: var(--space-3);
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius-ctl);
}

.digest-head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-bottom: var(--space-2);
}

.digest-line {
  margin: var(--space-1) 0;
  font-size: var(--fs-ui);
  color: var(--text-2);
  line-height: 1.7;
}

.first-hint { margin-bottom: var(--space-3); }
</style>
