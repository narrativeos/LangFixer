<script setup lang="ts">
/** 我的档案（学习者画像）+ 删除当前会话：自足段 */
import { LButton, LSection, LSelect } from '../../ui'
import { useGecStore } from '../../stores/gec'
import { useProfile } from '../../composables/useProfile'

const store = useGecStore()
const {
  profileNative, profileCefr, profileSaving, profileError, cefrOptions, NATIVE_OPTIONS,
  sessionDeleting, pendingDeleteCount, askDeleteCurrentSession, confirmDeleteCurrentSession,
  saveProfile, setProfileCefr,
} = useProfile()
</script>

<template>
    <LSection id="set-profile" class="settings-card" title="我的档案" desc="讲解时会自动考虑你的母语和语言水平：深度与示例自动贴合">
      <div class="field">
        <span class="field__label">母语</span>
        <div class="field__ctl">
          <input
            v-model="profileNative"
            class="l-input w-280"
            list="set-native-options"
            placeholder="如：中文（留空 = 不注入）"
          />
          <datalist id="set-native-options">
            <option v-for="n in NATIVE_OPTIONS" :key="n" :value="n" />
          </datalist>
        </div>
      </div>
      <div class="field">
        <span class="field__label">语言水平</span>
        <div class="field__ctl">
          <LSelect
            class="w-280"
            aria-label="语言水平"
            :model-value="profileCefr"
            :options="cefrOptions"
            @update:model-value="setProfileCefr"
          />
        </div>
      </div>
      <div class="actions">
        <LButton variant="primary" :loading="profileSaving" @click="saveProfile">保存档案</LButton>
        <!-- 删除会话：行内两步确认（弹窗配额只留给 发布 / 删资源包 / 回滚） -->
        <template v-if="pendingDeleteCount === null">
          <LButton
            variant="danger"
            :loading="sessionDeleting"
            :disabled="!store.sessionId"
            @click="askDeleteCurrentSession"
          >
            删除当前会话
          </LButton>
        </template>
        <span v-else class="confirm-inline">
          将移除该会话的 {{ pendingDeleteCount }} 条错题；你的复习进度会保留。
          <LButton variant="danger" size="sm" @click="confirmDeleteCurrentSession">删除会话</LButton>
          <LButton size="sm" @click="pendingDeleteCount = null">取消</LButton>
        </span>
        <span v-if="profileError" class="apply-err">{{ profileError }}</span>
        <span v-else class="hint">
          档案挂在当前会话（{{ store.sessionId || '保存时自动生成' }}）；
          讲解未指定档位时，自动采用档案里的语言水平
        </span>
      </div>
    </LSection>
</template>
