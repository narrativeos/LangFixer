<script setup lang="ts">
/** 依赖服务（探测 / 拉起 / 异地地址）：自足段 */
import { LButton, LDot, LInput, LSection, LTag } from '../../ui'
import { useGecStore } from '../../stores/gec'
import { useDepsPanel } from '../../composables/useDepsPanel'

const store = useGecStore()
const {
  depsBusy, depsMsg, depsAlt, depsRecheck, DEP_STATE_TEXT, DEP_STATE_TONE, DEP_DOT_TONE,
  recheckDeps, startDep, saveDepEndpoint,
} = useDepsPanel()
</script>

<template>
    <LSection v-if="store.caps.ops && store.deps.length" id="set-deps" class="settings-card"
      title="依赖服务" desc="服务启动后按资源自动拉起；未能就绪的服务逐项说明原因，等待处理（不会静默缺位）">
      <template #actions>
        <LButton variant="ghost" size="sm" :loading="depsRecheck" @click="recheckDeps">全部重新探测</LButton>
      </template>
      <div v-for="d in store.deps" :key="d.id" class="dep-row">
        <div class="dep-row__main">
          <LDot :tone="DEP_DOT_TONE[d.state]" />
          <span class="dep-row__label">{{ d.label }}</span>
          <LTag :tone="DEP_STATE_TONE[d.state]">{{ DEP_STATE_TEXT[d.state] }}</LTag>
          <LTag v-if="d.auto" tone="accent">自动拉起</LTag>
          <span class="sub">{{ d.endpoint || '未配置' }}</span>
        </div>
        <!-- 决策模型 ok 态也展示探测结果（含门控判据，审计 F7）；其余项 ok 态保持安静 -->
        <p v-if="(d.reason || d.hint) && (d.state !== 'ok' || d.id === 'decision')" class="hint">{{ d.reason || d.hint }}</p>
        <p v-if="depsMsg[d.id]" class="sub">{{ depsMsg[d.id] }}</p>
        <div v-if="d.managed && (d.state === 'failed' || d.state === 'skipped')" class="actions actions--mt">
          <LButton size="sm" :disabled="depsBusy[d.id]" @click="startDep(d)">拉起服务</LButton>
          <span class="hint">本机资源不足或上次拉起失败；若这台机器实在放不下，可部署到其他机器后填地址</span>
        </div>
        <div v-if="(d.id === 'decision' || d.id === 'l3') && (d.state === 'failed' || d.state === 'skipped')" class="dep-alt">
          <LInput v-model="depsAlt[d.id]" :placeholder="`该服务部署在其他机器？填地址（如 http://192.168.1.x:${d.id === 'decision' ? '4804' : '4806'}）`" />
          <LButton size="sm" :disabled="!((depsAlt[d.id] || '').trim()) || depsBusy[d.id]" @click="saveDepEndpoint(d)">保存其他地址并重测</LButton>
        </div>
      </div>
      <div class="hint">
        状态来自服务端监督器快照；拉起失败或资源不足时会保留原因供排查（日志见服务端 log/supervisor/）。
        如果某个服务你计划部署在其他机器上，请填写对应地址——不要让功能静默缺位。
      </div>
    </LSection>
</template>
