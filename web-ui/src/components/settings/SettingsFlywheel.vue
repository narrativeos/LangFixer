<script setup lang="ts">
/** 快速定案 · 训练飞轮：依赖面板核心的 l3Enabled 开关（prop 传入），其余自足 */
import { toRef } from 'vue'
import { LButton, LSection, LSegmented, LTag } from '../../ui'
import { useGecStore } from '../../stores/gec'
import { useFlywheel } from '../../composables/useFlywheel'

const props = defineProps<{ l3Enabled: boolean }>()
const store = useGecStore()
const {
  flywheelLang, flywheelStatus, flywheelLoading, retraining, retrainMsg,
  loadFlywheelStatus, doRetrain, flywheelLangOptions,
} = useFlywheel(toRef(props, 'l3Enabled'))
</script>

<template>
    <LSection v-if="l3Enabled && store.caps.ops" class="settings-card" title="快速定案 · 训练飞轮" desc="你确认采纳的纠错会持续汇入训练集，模型随使用变强">
      <template #actions>
        <LTag v-if="flywheelStatus?.retrain_ready" tone="warn">建议重训练</LTag>
        <LTag v-else tone="neutral">积累中</LTag>
      </template>
      <template v-if="flywheelStatus">
        <div class="field">
          <span class="field__label">语言</span>
          <div class="field__ctl">
            <LSegmented v-model="flywheelLang" :options="flywheelLangOptions" @update:model-value="loadFlywheelStatus()" />
          </div>
        </div>
        <div class="field">
          <span class="field__label">确认样本</span>
          <div class="field__ctl">
            <b>{{ flywheelStatus.samples }}</b> 条
            <span class="sub">（你采纳的纠错 = 正面样本；AI 复查确认没问题的句子 = 反面样本；按文本去重，上限 5000）</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">当前模型</span>
          <div class="field__ctl">
            <template v-if="flywheelStatus.service_available">
              {{ flywheelStatus.model || '—' }}
              <span v-if="flywheelStatus.f1 != null" class="sub">（dev F1 {{ flywheelStatus.f1.toFixed(3) }}）</span>
            </template>
            <span v-else class="apply-err">feature-model 服务不可达（仅本地样本统计可用）</span>
          </div>
        </div>
        <div class="field">
          <span class="field__label">上次重训练</span>
          <div class="field__ctl">
            {{ flywheelStatus.last_retrain_at ?? '从未' }}
          </div>
        </div>
        <div class="field">
          <span class="field__label">重训练</span>
          <div class="field__ctl">
            <LButton
              variant="primary"
              :loading="retraining"
              :disabled="!flywheelStatus.service_available"
              @click="doRetrain"
            >
              重训练并热切换
            </LButton>
            <span class="sub">
              合并确认样本 → 重训练 → dev 集评测；F1 显著退化（&gt; 0.02）时保留旧模型
            </span>
          </div>
        </div>
        <div v-if="retrainMsg" class="field">
          <span class="field__label"></span>
          <div class="field__ctl">
            <span :class="retrainMsg.startsWith('重训练失败') ? 'apply-err' : 'apply-ok'">{{ retrainMsg }}</span>
          </div>
        </div>
      </template>
      <div v-else class="hint hint--row">
        <span v-if="flywheelLoading" class="spin" aria-hidden="true"></span>
        飞轮状态不可用（feature-model 服务未启动或加载失败）
      </div>
      <div class="hint">
        采集来源：① 你在检测页「采纳」的 AI 检出的错误（正面样本，自动汇入）；
        ② 检测没发现错误（含 AI 复查确认没问题）时的原句自动汇入（反面样本）。
        提醒条件：上次重训练后新增 ≥ 10 条（从未训练过则累计 ≥ 30）且距上次重训练 ≥ 7 天。
      </div>
    </LSection>
</template>
