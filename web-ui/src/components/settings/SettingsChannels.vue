<script setup lang="ts">
/** 外部审校渠道：自足段（保存走 /gec/providers/channel，不搭面板底部「保存设置」） */
import { identity } from '../../lib/auth'
import { isTauri } from '../../api/client'
import { LButton, LCheckbox, LSection, LSelect, LSwitch, LTag } from '../../ui'
import { useGecStore } from '../../stores/gec'
import { useProviderChannels } from '../../composables/useProviderChannels'

const store = useGecStore()
const {
  channelDraft, channelEndpoints, channelSaving, channelSavedMsg, channelError,
  channelFormOptions, channelStrategyOptions, channelFallbackOptions,
  channelSamplePct, channelPerDoc, channelDailyBudget, toggleChannelEndpoint, saveChannel,
} = useProviderChannels()
</script>

<template>
    <LSection
      v-if="store.caps.proofreading && !isTauri"
      id="set-channel"
      class="settings-card"
      title="外部审校渠道"
      desc="第三方校对端点后台补充：本地结果照常先出，外部回包后服务端融合；独报行永不自动替换"
    >
      <template #actions>
        <LTag :tone="channelDraft?.enabled ? 'ok' : 'neutral'">{{ channelDraft?.enabled ? '开启' : '关闭' }}</LTag>
      </template>
      <template v-if="channelDraft">
        <div class="field">
          <span class="field__label">启用渠道</span>
          <div class="field__ctl">
            <LSwitch v-model="channelDraft.enabled" aria-label="启用外部审校渠道" />
            <span class="sub">关闭后检测完全不外呼（本地链路零影响）；首次实调前会按批弹窗征求授权</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">渠道形态</span>
          <div class="field__ctl">
            <LSelect v-model="channelDraft.form" :options="channelFormOptions" />
          </div>
        </div>
        <div class="field">
          <span class="field__label">端点勾选</span>
          <div class="field__ctl field__ctl--checks">
            <span v-for="ep in channelEndpoints" :key="ep.id" class="channel-ep-row">
              <LCheckbox
                :model-value="channelDraft.endpoints.includes(ep.id)"
                :disabled="!ep.gate_passed || !ep.enabled"
                :label="ep.identity + '@' + ep.id + '（臂 ' + ep.arm_name + '）'"
                @update:model-value="(v: boolean) => toggleChannelEndpoint(ep.id, v)"
              />
              <LTag v-if="!ep.gate_passed" tone="warn">未过 E6 探测门，不可勾</LTag>
              <LTag v-else-if="!ep.enabled" tone="neutral">未启用</LTag>
            </span>
            <span v-if="channelEndpoints.length === 0" class="sub">尚未注册端点实例：到进化中心「端点」页注册并过探测后再勾</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">融合策略</span>
          <div class="field__ctl">
            <LSelect v-model="channelDraft.strategy" :options="channelStrategyOptions" />
            <span class="hint hint--block">重叠句服务端始终本地优先并标共识（also_found_by）；此策略只管外部独报句的去向</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">兜底位分流</span>
          <div class="field__ctl">
            <LSelect v-model="channelDraft.fallback_mode" :options="channelFallbackOptions" />
            <input v-model="channelSamplePct" class="l-input w-120" type="number" min="0" max="100" />
            <span class="sub">% · dual 模式按采样在 LLM ∥ 端点间分流</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">护栏</span>
          <div class="field__ctl">
            <input v-model="channelPerDoc" class="l-input w-120" type="number" min="1" />
            <span class="sub">句 · 每文档实调上限（超出部分标注缺口）</span>
            <input v-model="channelDailyBudget" class="l-input w-120" type="number" min="1" />
            <span class="sub">句 · 日预算（熔断后当日自动降级）</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">结果缓存</span>
          <div class="field__ctl">
            <LSwitch v-model="channelDraft.cache" aria-label="缓存外部调用结果" />
            <span class="sub">同句 × 同端点配置指纹命中即复用，重跑不重复计费；新端点首跑始终实调</span>
          </div>
        </div>
        <div class="actions">
          <LButton variant="primary" :loading="channelSaving" @click="saveChannel">保存渠道设置</LButton>
          <span v-if="channelSavedMsg" class="saved">{{ channelSavedMsg }}</span>
          <span v-else-if="channelError" class="apply-err">{{ channelError }}</span>
        </div>
        <div class="hint">
          灰区分流（fallback）形态的 gray_spans 数据源后续批接入：当前该形态不外呼并在横幅说明原因。
          勾选了未上线实例会被服务端点名跳过（不静默）；熔断/预算耗尽时只降级不 abort，缺口句在列表横幅标注。
        </div>
      </template>
      <div v-else class="hint">{{ channelError ? `渠道设置加载失败：${channelError}` : '渠道设置加载中…' }}</div>
    </LSection>
</template>
