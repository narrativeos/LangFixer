<script setup lang="ts">
/** 工作场景与角色（能力位门控）：自足段——composable 自带状态与解锁流程 */
import { identity } from '../../lib/auth'
import { isTauri } from '../../api/client'
import { LButton, LSection, LSwitch } from '../../ui'
import { useGecStore } from '../../stores/gec'
import { useOpsCaps } from '../../composables/useOpsCaps'

const store = useGecStore()
const { showOpsToken, opsToken, opsUnlocking, opsUnlockError, showOpsKey, onCapToggle, unlockOps } = useOpsCaps()
</script>

<template>
    <LSection id="set-caps" class="settings-card" title="工作场景与角色" desc="检测工作区对所有人共享；以下扩展按需开启">
      <div class="cap-row">
        <div>
          <b>语言学习</b>
          <div class="sub">「练习与复习」入口、学习者档案（按母语与语言水平个性化讲解）</div>
        </div>
        <LSwitch :model-value="store.caps.learning" aria-label="语言学习" @update:model-value="(v: boolean) => onCapToggle('learning', v)" />
      </div>
      <div class="cap-row">
        <div>
          <b>编校工作</b>
          <div class="sub">载体审校工作区：图片文字提取 → 检测 → 落点画框 → 回写 / 正误表导出</div>
        </div>
        <LSwitch :model-value="store.caps.proofreading" aria-label="编校工作" @update:model-value="(v: boolean) => onCapToggle('proofreading', v)" />
      </div>
      <div class="cap-row">
        <div>
          <b>平台运营</b>
          <div class="sub">规则管理、知识维护、进化中心，以及检测能力的高级设置（面向平台维护者）</div>
        </div>
        <LSwitch :model-value="store.caps.ops" aria-label="平台运营" @update:model-value="(v: boolean) => onCapToggle('ops', v)" />
      </div>
      <div v-if="showOpsToken" class="ops-unlock">
        <input
          v-model="opsToken"
          class="l-input"
          :type="showOpsKey ? 'text' : 'password'"
          placeholder="运营 token（服务端 GEC_TABLES_UPDATE_TOKEN）"
        />
        <LButton variant="ghost" size="sm" @click="showOpsKey = !showOpsKey">{{ showOpsKey ? '隐藏' : '显示' }}</LButton>
        <LButton variant="primary" :loading="opsUnlocking" @click="unlockOps">验证并解锁</LButton>
        <span v-if="opsUnlockError" class="apply-err">{{ opsUnlockError }}</span>
      </div>
      <!-- 解锁后的账号管理串联：运营 token 与超管密钥是两套凭证，试用账号不在本卡管 -->
      <div v-if="store.caps.ops && !isTauri && identity.gateway" class="ops-account">
        <span class="sub">
          {{
            identity.admin
              ? '试用账号管理在「接入」页的密钥分发：每行「建账号」生成登录用户名与一次性临时口令（首登催改），“重置口令”作废旧口令与在途会话。本卡解锁的运营 token 只管规则 / 知识 / 进化等写端点——账号写端点归超管密钥。'
              : '本卡解锁的运营 token 只管规则 / 知识 / 进化等写端点；试用账号（用户名 + 口令）需用超管密钥登录后，在「接入」页密钥分发每行的「账号」列创建或重置。'
          }}
        </span>
        <LButton size="sm" variant="ghost" @click="store.requestNav('access')">
          去接入页
        </LButton>
      </div>
      <p class="desc">
        能力位是本机偏好（仅保存在此设备）。超管身份下平台运营自动开启（写端点本身受服务端鉴权保护）；
        其余情形 web 形态解锁需 token 验证，未解锁时相关写端点仍受服务端 token 保护。
      </p>
    </LSection>
</template>
