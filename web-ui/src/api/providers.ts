/**
 * API 域：端点管理与生产外部审校渠道
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { ChannelRunResponse, ErrorItem, ProbeResponse, ProviderChannelSettings, ProviderEndpointView, ProviderUpsertRequest, ProvidersView } from '../types'
import { http, inTauri, rethrowApiError } from './transport'

export const providersApi = {
  // ─── 进化中心 · 端点管理（api-server routes/providers.rs；画布 N01–N04） ───
  // 桌面端不随包分发外部校对端点运行时：每个面都明确报错，不走 http。

  /** GET /gec/providers — 身份枚举 + 端点列表（密钥脱敏为 has_key；熔断态实时） */
  providersList(): Promise<ProvidersView> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .get<ProvidersView>('/gec/providers')
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/endpoints — upsert 端点（配置变更 ⇒ E6 门与上线态失效） */
  providersUpsert(payload: ProviderUpsertRequest): Promise<ProviderEndpointView> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .post<ProviderEndpointView>('/gec/providers/endpoints', payload)
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/probe — 样例句实调（N03：映射率预览 + can_go_live；
   *  通过则服务端已持久化 gate_passed；离线模式 403） */
  providersProbe(id: string, sampleText: string): Promise<ProbeResponse> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .post<ProbeResponse>('/gec/providers/probe', { endpoint_id: id, sample_text: sampleText })
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/endpoints/:id/enabled — 上下线（未过 E6 门服务端回 409 拒上线） */
  providersSetEnabled(id: string, enabled: boolean): Promise<ProviderEndpointView> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .post<ProviderEndpointView>(`/gec/providers/endpoints/${encodeURIComponent(id)}/enabled`, {
        enabled,
      })
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** DELETE /gec/providers/endpoints/:id — 删除（评测报告引用检查 → 409，原文展示） */
  providersDelete(id: string): Promise<{ deleted: string }> {
    if (inTauri) return Promise.reject(new Error('端点管理暂不在桌面端提供'))
    return http
      .delete<{ deleted: string }>(`/gec/providers/endpoints/${encodeURIComponent(id)}`)
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  // ─── 生产外部审校渠道（第五批，画布 provider-workflow；桌面端不随包分发） ───

  /** GET /gec/providers/channel — 渠道设置段 */
  providersChannelGet(): Promise<ProviderChannelSettings> {
    if (inTauri) return Promise.reject(new Error('外部审校渠道暂不在桌面端提供'))
    return http
      .get<ProviderChannelSettings>('/gec/providers/channel')
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** PUT /gec/providers/channel — 渠道设置写入（非法枚举/未知实例 → 400） */
  providersChannelSet(payload: ProviderChannelSettings): Promise<ProviderChannelSettings> {
    if (inTauri) return Promise.reject(new Error('外部审校渠道暂不在桌面端提供'))
    return http
      .put<ProviderChannelSettings>('/gec/providers/channel', payload)
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

  /** POST /gec/providers/channel — 后台渐进合并执行（detect 成功后发起；
   *  离线 403 / 未启用未上线 409；成功返回已融合结果 + 缺口标注） */
  providersChannelRun(payload: {
    lang: string
    text: string
    local_errors: ErrorItem[]
    gray_spans?: [number, number][]
  }): Promise<ChannelRunResponse> {
    if (inTauri) return Promise.reject(new Error('外部审校渠道暂不在桌面端提供'))
    return http
      .post<ChannelRunResponse>('/gec/providers/channel', payload, { timeout: 120_000 })
      .then((r) => r.data)
      .catch(rethrowApiError)
  },

}
