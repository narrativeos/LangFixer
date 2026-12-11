<script setup lang="ts">
/** LToaster：Reka Toast 家族上的行为层（S2，方案见 docs/UI_REKA_MIGRATION.md）。
 * 公共面不变：toast()/dismissToast()/toasts 仍出自 ./toast（34 个调用方零改动）；
 * 类名 l-toast / l-t-* 保留，视觉仍由 ui.css 供给。
 * 换到的：ToastViewport 内建 aria-live 播报（替代手写 role=status）、
 * ToastAction 的 altText/焦点语义、ToastRoot 的 presence 挂载钩子。 */
import {
  ToastProvider, ToastViewport, ToastRoot,
  ToastTitle, ToastAction,
} from 'reka-ui'
import { dismissToast, toasts } from './toast'
</script>

<template>
  <ToastProvider label="通知">
    <ToastViewport class="l-toaster">
      <ToastRoot v-for="t in toasts" :key="t.id" class="l-toast">
        <ToastTitle :class="t.tone !== 'info' ? `l-t-${t.tone}` : ''">
          {{ t.message }}
        </ToastTitle>
        <ToastAction v-if="t.action" :alt-text="t.action.label"
                     @click="t.action.onClick(); dismissToast(t.id)">
          {{ t.action.label }}
        </ToastAction>
      </ToastRoot>
    </ToastViewport>
  </ToastProvider>
</template>