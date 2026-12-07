/**
 * API 域：站点巡检（只读：patrol/ 数据文件；巡检由 site-patrol CLI 执行）
 *
 * 由 client.ts 组合进 api 门面；新增端点放对域，别再堆回 client.ts。
 */
import { http } from './transport'

export const patrolApi = {
  // ── 站点巡检（只读：patrol/ 数据文件；巡检由 site-patrol CLI 执行）──
  patrolSites(): Promise<{
    sites: {
      site: { domain: string; shape: string; scheme?: string; authorized?: boolean; note?: string; added?: string }
      summary: { patrolled: boolean; pages: number; pages_with_sig: number; sig_total: number; resolved: number; last_run: string }
    }[]
  }> {
    return http.get('/patrol/sites').then((r) => r.data)
  },
  patrolState(domain: string): Promise<{
    domain: string
    last_run: string | null
    resolved: string[]
    pages: { url: string; n_sig: number; sigs: string[]; sha: string }[]
  }> {
    return http.get('/patrol/state', { params: { domain } }).then((r) => r.data)
  },
  patrolReports(): Promise<{ reports: { run: string }[] }> {
    return http.get('/patrol/reports').then((r) => r.data)
  },
  patrolPageIssues(domain: string, url: string): Promise<{
    url: string
    http?: number
    chars?: number
    dead?: boolean
    issues?: { type: string; rule_id: string | null; message: string; original: string; suggestion: string; context: string }[]
    error?: string
  }> {
    return http.get('/patrol/page-issues', { params: { domain, url } }).then((r) => r.data)
  },
  patrolReport(run: string): Promise<{ run: string; md: string }> {
    return http.get('/patrol/report', { params: { run } }).then((r) => r.data)
  },
  patrolAdd(body: {
    domain: string
    authorized?: boolean
    note?: string
    // 不传 shape 等形态字段 = 后台 probe 自动适配；传了则显式字段优先
    scheme?: string
    shape?: string
    columns?: string[]
    article_re?: string
    url_template?: string
    seeds?: string[]
    id_range?: number[]
    max_pages?: number
  }): Promise<{ site: Record<string, unknown>; probe_notes: string[] }> {
    return http.post('/patrol/sites', body).then((r) => r.data)
  },
  patrolRun(domain: string, deep = false): Promise<{ job_id: string; status: string }> {
    return http.post('/patrol/run', { domain, deep }).then((r) => r.data)
  },
  patrolJobs(): Promise<{
    jobs: {
      id: string
      domain: string
      status: string
      started_at: string
      finished_at: string | null
      exit_code: number | null
      deep?: boolean
      log_lines: number
    }[]
  }> {
    return http.get('/patrol/jobs').then((r) => r.data)
  },
  patrolJob(id: string, offset = 0): Promise<{
    id: string
    domain: string
    status: string
    started_at: string
    finished_at: string | null
    exit_code: number | null
    log_lines: number
    log: string[]
  }> {
    return http.get(`/patrol/job/${encodeURIComponent(id)}`, { params: { offset } }).then((r) => r.data)
  },
  patrolJobCancel(id: string): Promise<{ id: string; status: string }> {
    return http.post(`/patrol/job/${encodeURIComponent(id)}/cancel`).then((r) => r.data)
  },
}
