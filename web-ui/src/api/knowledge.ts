/**
 * API 域：知识源与语料——知识源 / 挖掘会话 / 草稿 / 数据集导出导入清理 / 召回自测
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import type { ApplyReport, IngestDraftItem, IngestSessionDetail, IngestSessionSummary, IngestStartResponse, KnowledgePoint, KnowledgeSource, MergePlan, PackCleanResponse, PackExportResult, PackImportResponse, PackSummary, ParsedDocPreview, RecallTestResult, RulePlan } from '../types'
import { http, inTauri, normalizeBlobError, tauri } from './transport'


/** 浏览器端导出 zip：请求 ?format=zip 附件并触发浏览器下载 */
async function exportZipDownload(sourceId: string): Promise<PackExportResult> {
  try {
    const resp = await http.post(
      `/gec/knowledge/dataset/${encodeURIComponent(sourceId)}/export`,
      null,
      { params: { format: 'zip' }, responseType: 'blob' },
    )
    const blob = resp.data as Blob
    const disposition = String(resp.headers?.['content-disposition'] ?? '')
    const match = disposition.match(/filename="?([^";]+)"?/)
    const filename = match?.[1] ?? `${sourceId}-resource-pack.zip`
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    a.click()
    URL.revokeObjectURL(url)
    return { filename, size_bytes: blob.size }
  } catch (e) {
    throw await normalizeBlobError(e)
  }
}

export const knowledgeApi = {
  listKnowledgeSources(): Promise<KnowledgeSource[]> {
    if (inTauri) return tauri!.invoke('knowledge_sources').then((r) => r as KnowledgeSource[])
    return http.get<KnowledgeSource[]>('/gec/knowledge/sources').then((r) => r.data)
  },

  /** GET /gec/knowledge/points?lang=&source_id= — 知识点列表（可按知识源过滤；
   *  桌面端：invoke knowledge_points） */
  listKnowledgePoints(lang: string, sourceId?: string): Promise<KnowledgePoint[]> {
    if (inTauri)
      return tauri!
        .invoke('knowledge_points', { lang, sourceId: sourceId ?? null })
        .then((r) => r as KnowledgePoint[])
    return http
      .get<KnowledgePoint[]>('/gec/knowledge/points', {
        params: { lang, ...(sourceId ? { source_id: sourceId } : {}) },
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest — 一键导入：注册知识源 + 正文分块 + 后台逐块 agent 挖掘
   *  （桌面端：invoke start_ingest） */
  startIngest(body: {
    source_id: string
    title: string
    author?: string
    edition?: string
    lang: string
    license_scope?: string
    text: string
  }): Promise<IngestStartResponse> {
    if (inTauri)
      return tauri!.invoke('start_ingest', { req: body }).then((r) => r as IngestStartResponse)
    return http.post<IngestStartResponse>('/gec/knowledge/ingest', body).then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest — 导入会话摘要列表（桌面端：invoke ingest_sessions） */
  listIngestSessions(): Promise<IngestSessionSummary[]> {
    if (inTauri) return tauri!.invoke('ingest_sessions').then((r) => r as IngestSessionSummary[])
    return http.get<IngestSessionSummary[]>('/gec/knowledge/ingest').then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest/:id — 会话详情（进度/草稿/错误/状态；桌面端：invoke ingest_session） */
  getIngestSession(sourceId: string): Promise<IngestSessionDetail> {
    if (inTauri)
      return tauri!.invoke('ingest_session', { sourceId }).then((r) => r as IngestSessionDetail)
    return http.get<IngestSessionDetail>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}`).then(
      (r) => r.data,
    )
  },

  /** GET /gec/knowledge/ingest/:id/drafts — 草稿明细（含逐条归并预判；桌面端：invoke ingest_drafts） */
  listIngestDrafts(sourceId: string): Promise<IngestDraftItem[]> {
    if (inTauri) return tauri!.invoke('ingest_drafts', { sourceId }).then((r) => r as IngestDraftItem[])
    return http
      .get<IngestDraftItem[]>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/drafts`)
      .then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest/:id/plan — 发布预览（归并计划；桌面端：invoke ingest_plan） */
  getIngestPlan(sourceId: string): Promise<MergePlan> {
    if (inTauri) return tauri!.invoke('ingest_plan', { sourceId }).then((r) => r as MergePlan)
    return http
      .get<MergePlan>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/plan`)
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest/:id/publish — 人工一键发布（热更新知识库；
   *  服务器设置 GEC_TABLES_UPDATE_TOKEN 时需 token；桌面端：invoke publish_ingest） */
  publishIngest(sourceId: string, token?: string): Promise<ApplyReport> {
    if (inTauri)
      return tauri!.invoke('publish_ingest', { sourceId }).then((r) => r as ApplyReport)
    return http
      .post<ApplyReport>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/publish`, null, {
        headers: token ? { 'X-Tables-Update-Token': token } : undefined,
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest/:id/discard — 放弃会话（丢弃草稿；桌面端：invoke discard_ingest） */
  discardIngest(sourceId: string): Promise<{ source_id: string; dropped_drafts: number }> {
    if (inTauri)
      return tauri!
        .invoke('discard_ingest', { sourceId })
        .then((r) => r as { source_id: string; dropped_drafts: number })
    return http
      .post<{ source_id: string; dropped_drafts: number }>(
        `/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/discard`,
      )
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/parse-preview — 书本文件解析预览（不落状态；
   *  桌面端：invoke parse_preview） */
  parsePreview(filename: string, data: Uint8Array): Promise<ParsedDocPreview> {
    if (inTauri)
      return tauri!
        .invoke('parse_preview', { filename, data: Array.from(data) })
        .then((r) => r as ParsedDocPreview)
    return http
      .post<ParsedDocPreview>('/gec/knowledge/parse-preview', data, {
        params: { filename },
        headers: { 'Content-Type': 'application/octet-stream' },
      })
      .then((r) => r.data)
  },

  /** 文件上传导入：解析 + 章节选择 + 分块 + 后台逐块挖掘
   *  （桌面端：invoke start_ingest_file） */
  startIngestFile(body: {
    filename: string
    data: Uint8Array
    source_id: string
    title?: string
    author?: string
    edition?: string
    lang: string
    license_scope?: string
    chapters?: number[]
  }): Promise<IngestStartResponse> {
    if (inTauri)
      return tauri!
        .invoke('start_ingest_file', {
          req: { ...body, data: Array.from(body.data) },
        })
        .then((r) => r as IngestStartResponse)
    return http
      .post<IngestStartResponse>('/gec/knowledge/ingest/upload', body.data, {
        params: {
          filename: body.filename,
          source_id: body.source_id,
          title: body.title ?? '',
          author: body.author ?? '',
          edition: body.edition ?? '',
          lang: body.lang,
          license_scope: body.license_scope ?? 'internal_test',
          ...(body.chapters && body.chapters.length ? { chapters: body.chapters.join(',') } : {}),
        },
        headers: { 'Content-Type': 'application/octet-stream' },
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/ingest/:id/derive-rules — 开启归因规则派生
   *  （知识点挖掘完成后、发布前；桌面端：invoke derive_rules） */
  deriveIngestRules(sourceId: string): Promise<{ source_id: string; batches_total: number }> {
    if (inTauri)
      return tauri!
        .invoke('derive_rules', { sourceId })
        .then((r) => r as { source_id: string; batches_total: number })
    return http
      .post<{ source_id: string; batches_total: number }>(
        `/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/derive-rules`,
      )
      .then((r) => r.data)
  },

  /** GET /gec/knowledge/ingest/:id/rules-plan — 规则归并预览（null = 无规则草稿；
   *  桌面端：invoke ingest_rules_plan） */
  getIngestRulesPlan(sourceId: string): Promise<RulePlan | null> {
    if (inTauri) return tauri!.invoke('ingest_rules_plan', { sourceId }).then((r) => r as RulePlan | null)
    return http
      .get<RulePlan | null>(`/gec/knowledge/ingest/${encodeURIComponent(sourceId)}/rules-plan`)
      .then((r) => r.data)
  },

  /** GET /gec/knowledge/dataset/:id — 资源包盘点（点数/规则数/aux/草稿清单；
   *  删除前预览；桌面端：invoke dataset_summary） */
  datasetSummary(sourceId: string): Promise<PackSummary> {
    if (inTauri) return tauri!.invoke('dataset_summary', { sourceId }).then((r) => r as PackSummary)
    return http
      .get<PackSummary>(`/gec/knowledge/dataset/${encodeURIComponent(sourceId)}`)
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/dataset/:id/export?format=zip — 打包导出为 zip 压缩包：
   *  浏览器端直接触发下载（文件名 {source_id}-resource-pack.zip）；
   *  桌面端先弹原生「另存为」选择保存位置（dialog 插件），取消返回 null */
  async exportDataset(sourceId: string): Promise<PackExportResult | null> {
    if (inTauri) {
      const target = (await tauri!
        .invoke('plugin:dialog|save', {
          options: {
            title: '导出资源包（zip 压缩包）',
            defaultPath: `${sourceId}-resource-pack.zip`,
            filters: [{ name: '资源包压缩包', extensions: ['zip'] }],
          },
        })
        .catch(() => null)) as string | null
      if (!target) return null
      return (await tauri!.invoke('dataset_export', {
        sourceId,
        path: target,
      })) as PackExportResult
    }
    return exportZipDownload(sourceId)
  },

  /** 删除前自动备份：不弹「另存为」——桌面端写默认导出目录（同名自动加时间戳），
   *  浏览器端直接下载；失败由调用方中止删除 */
  async exportDatasetBackup(sourceId: string): Promise<PackExportResult> {
    if (inTauri)
      return (await tauri!.invoke('dataset_export', { sourceId })) as PackExportResult
    return exportZipDownload(sourceId)
  },

  /** POST /gec/knowledge/dataset/import — 导入资源包（请求体 = zip 压缩包或裸
   *  资源包 JSON 字节；校验通过后知识库热更新 + 决策表按 _meta 合并 + 决策数据
   *  写回；服务器设置 token 时需携带；桌面端：invoke dataset_import_bytes） */
  importDataset(data: Uint8Array, token?: string): Promise<PackImportResponse> {
    if (inTauri)
      return tauri!
        .invoke('dataset_import_bytes', { data: Array.from(data) })
        .then((r) => r as PackImportResponse)
    return http
      .post<PackImportResponse>('/gec/knowledge/dataset/import', data, {
        headers: {
          'Content-Type': 'application/octet-stream',
          ...(token ? { 'X-Tables-Update-Token': token } : {}),
        },
        transformRequest: (d) => d,
      })
      .then((r) => r.data)
  },

  /** POST /gec/knowledge/dataset/:id/clean — 删除资源包（知识库 + 决策表该源规则行 +
   *  决策数据 + 草稿；keepOrphanPoints=true 保留失去全部背书的点；
   *  桌面端：invoke dataset_clean） */
  cleanDataset(
    sourceId: string,
    keepOrphanPoints?: boolean,
    token?: string,
  ): Promise<PackCleanResponse> {
    if (inTauri)
      return tauri!
        .invoke('dataset_clean', { sourceId, keepOrphanPoints: keepOrphanPoints ?? false })
        .then((r) => r as PackCleanResponse)
    return http
      .post<PackCleanResponse>(
        `/gec/knowledge/dataset/${encodeURIComponent(sourceId)}/clean`,
        null,
        {
          params: keepOrphanPoints ? { keep_orphan_points: '1' } : undefined,
          headers: token ? { 'X-Tables-Update-Token': token } : undefined,
        },
      )
      .then((r) => r.data)
  },

  /** PUT /gec/rules/:id/toggle — 切换规则开关（桌面端：invoke toggle_rule） */
  testKnowledgeRecall(
    lang: string,
    text: string,
    candidate: { text: string; error_type: string; correction: string },
  ): Promise<RecallTestResult> {
    if (inTauri)
      return tauri!
        .invoke('test_knowledge_recall', { lang, text, candidate })
        .then((r) => r as RecallTestResult)
    return http
      .post<RecallTestResult>('/gec/knowledge/recall-test', { lang, text, candidate })
      .then((r) => r.data)
  },

  /**
   * GET /gec/history — 分页列出检测历史（桌面端：invoke list_history，同构 { items, total, offset, limit }）
   * q = 全文关键词（服务端字面子串匹配）；offset = 页偏移
   */
}
