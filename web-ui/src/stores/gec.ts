import { errMsg, isCancelError } from '../lib/err'
import { isVerdictOnly } from '../lib/errorDisplay'
import { applyCorrections } from '../lib/correct'
import { loadCaps, saveCaps, type Caps } from '../lib/caps'
import {
  applyStageEvents,
  markStagesCanceled,
  stageViewsFromTimings,
  type StageView,
} from '../lib/pipeline'
import { defineStore } from 'pinia'
import { api, isTauri } from '../api/client'
import type {
  AnalyzedError,
  AppSettings,
  ChannelRunResponse,
  DecisionTableMeta,
  DepStatus,
  DetectTimings,
  LayerReport,
  ProviderChannelSettings,
  QualityReport,
  ErrorItem,
  ExplainResponse,
  LanguageInfo,
  StageEvent,
} from '../types'

/** 分阶段进度条：Web 端轮询定时器 + 在飞标记（模块级，不响应式） */
let progressTimer: number | undefined
let progressPolling = false
/** P01 实调授权账（按批 = 本文档；会话内存态，与测评侧发起页同纪律） */
const channelApprovedDocs = new Set<string>()
/** 轮询发起序号：后发结果覆盖先发（响应乱序时陈旧快照不得落库） */
let pollSeq = 0

export interface LlmExplainState {
  loading: boolean
  explanation: string
  exercises: string
  meta: { model: string; template: string; template_version: string } | null
  /** true = LLM 未配置（503/502），已回退静态建议 */
  fallback: boolean
}

/** 后端不可达时的兜底文案（与 gec-zh / gec-en / gec-ja 检测器实现一致） */
const FALLBACK_LANGS: LanguageInfo[] = [
  { lang: 'zh', name: '中文', nlp_service: 'HanLP v2（分词 + POS + NER）', engine: 'rule' },
  { lang: 'en', name: '英文', nlp_service: 'HanLP 英文（分词 + POS）', engine: 'rule' },
  { lang: 'ja', name: '日文', nlp_service: 'Sudachi（分词 + 词性）', engine: 'rule' },
]

/** 草稿持久化（防误刷丢稿）：text / lang / level / sessionId 定时写 localStorage。
 *  隐私模式等写入失败静默降级（下次照常尝试）。 */
const DRAFT_KEY = 'langfixer.draft.v1'

interface Draft {
  text: string
  lang: string
  level: number
  sessionId: string
}

function restoreDraft(): Partial<Draft> {
  try {
    const raw = localStorage.getItem(DRAFT_KEY)
    if (!raw) return {}
    const d = JSON.parse(raw) as Partial<Draft>
    return {
      text: typeof d.text === 'string' ? d.text : '',
      lang: typeof d.lang === 'string' ? d.lang : 'zh',
      level: d.level === 2 || d.level === 3 ? d.level : 1,
      sessionId: typeof d.sessionId === 'string' ? d.sessionId : '',
    }
  } catch {
    return {}
  }
}

/** 检测请求的中止控制器（非响应性：仅 Web 端透传 axios signal；
 *  桌面端 invoke 无法中断，取消语义 = 返回结果到达后丢弃） */
let detectController: AbortController | null = null

export const useGecStore = defineStore('gec', {
  state: () => {
    const draft = restoreDraft()
    return {
      lang: draft.lang ?? 'zh',
      text: draft.text ?? '',
      errors: [] as ErrorItem[],
    analyzed: [] as AnalyzedError[],
    loading: false,
    /** 当前正在执行的检测动作（区分「检测 + 归因」/「仅检测」/「深度重查」三个按钮：
     *  一个在执行时，其余按钮应呈禁用态而非等待态；null = 空闲） */
    detectKind: null as 'analyze' | 'detect' | 'detectLlm' | null,
    errorMsg: '',
    /** 检测是否已完成（区分"尚未检测"与"检测完成但未发现错误"） */
    detectCompleted: false,
    /** 本次结果来自历史复用（重复检测 + 参数一致 + 无 LLM；前端据此展示「来自历史」提示） */
    fromHistory: false,
    /** 本次结果命中 LRU 缓存回放（同文本 + 参数一致；本次未重跑检测） */
    fromCache: false,
    /** 决策模型是否弃权（仅决策层启用时有意义；前端据此展示提示） */
    decisionAbstained: false,
    /** LLM 兜底层实际执行且未检出错误（「LLM 复查确认干净」；
     *  前端区分「仅规则层未查出」与「LLM 复查确认无错误」两种空态） */
    llmConfirmedClean: false,
    /** 本次检测的层级贡献摘要（ResultsPanel「检测路径」；未实际检测时为 null） */
    layers: null as LayerReport[] | null,
    /** 本次检测结果质量自描述（partial/degraded 时 ResultsPanel 展示徽标；
     *  缓存/历史回放与旧服务端为 null；仅 full 的结果会进后端缓存/历史） */
    quality: null as QualityReport | null,
    /** 生产外部审校渠道（第五批，画布 provider-workflow：C01 开关 / P01 授权 / R01–R02 渐进合并 / E1–E3 降级） */
    channel: {
      /** 渠道设置段（懒加载；null = 未拉到，旧服务端无此路由时保持 null） */
      settings: null as ProviderChannelSettings | null,
      /** 渠道 chip 态：off 关 / running 后台外呼中 / done 已并入 / blocked 降级（E1/E3） */
      status: 'off' as 'off' | 'running' | 'done' | 'blocked',
      /** P01：待确认实调的文档键（空串 = 无） */
      confirmDocKey: '',
      /** 最近一轮渠道结果（R02 横幅：实调句数/独报/共识/缺口/熔断） */
      last: null as ChannelRunResponse | null,
      /** blocked 原因文案（本地结果不受影响） */
      note: '',
    },
    tables: [] as DecisionTableMeta[],
    activeLang: 'zh',
    tableDraft: '',
    tableStatus: '',
    /** 语言 / 引擎元信息（来自后端，前端不再硬编码引擎文案） */
    languages: [] as LanguageInfo[],
    /** 会话 ID（Editor 输入，讲解/归因共用） */
    sessionId: draft.sessionId ?? '',
    /** 能力位（角色门控）：learning 学习扩展 / proofreading 编校扩展 / ops 平台运营扩展。
     *  本地偏好（localStorage 持久化），门控导航与视图；ops 的服务端防线是 token 鉴权端点 */
    caps: loadCaps() as Caps,
    /** 全局复习队列到期数（导航「练习与复习」徽章；refreshReviewDue 保鲜） */
    reviewDue: 0,
    /** 讲解目标语言（空 = 跟随检测语言） */
    targetLanguage: '',
    /** 分类过滤（纯前端展示过滤，作用于检测结果列表；空 = 不过滤；不再作为检测参数下发） */
    categoryFilter: '',
    /** 细分类型过滤（error_type 维度，分类过滤之下的第二级；空 = 不过滤） */
    typeFilter: '',
    /** 检查模式（内部 level，对用户展示为 快速检查/标准检查/深度扫描）：1 = 规则（+ 决策模型，默认启用）；2 = + L3 门控（L3 弃权 → LLM 兑底；L3 未启用时回退决策模型弃权语义）；3 = + 强制 LLM */
    level: draft.level ?? 1,
    /** 决策模型层启用状态——zh v2 trackb 门控达标后**默认开启**（EVOLUTION.md #11.19 补五，
     *  产品拍板重新接入产品路径；GET /gec/settings 的 decision.enabled 加载后同步，
     *  此处占位值与服务端默认一致；与检测页「标准检查」对齐：L3 未启用时其弃权兑底依赖它） */
    decisionEnabled: true,
    /** LLM 已配置（来自 GET /gec/settings 的 llm.enabled；检测管线 ③ LLM 兜底层状态显示用） */
    llmEnabled: false,
    /** 嵌入引擎已配置（来自 GET /gec/settings 的 embedding.endpoint；未配置时 ②.5 知识向量召回静默跳过） */
    embeddingConfigured: false,
    /** ②.5 知识短路门是否开启（GEC_KNOWLEDGE_LLM_GATE=1；GET /gec/settings 的 knowledge_status.llm_gate） */
    knowledgeLlmGate: false,
    /** 学习知识积累条数按语言（zh 长期为 0 = 中文积累不足，前端状态卡片如实展示） */
    knowledgeCounts: { zh: 0, en: 0, ja: 0 } as { zh: number; en: number; ja: number },
    /** 依赖服务状态快照（GET /gec/deps；运营台「依赖服务」卡片与状态条 chip 用；
     *  桌面端 / 网关受限形态为空数组） */
    deps: [] as DepStatus[],
    /** 拉起中轮询定时器：启动监督是异步的，快照里有 starting 就隔几秒重拉直到落定，
     *  否则登录后状态条会停在「拉起中」，直到进一次设置页才刷新 */
    depsPollTimer: null as ReturnType<typeof setTimeout> | null,
    depsPollTries: 0,
    /** L3 特征模型层已启用（来自 GET /gec/settings 的 l3.enabled；三期：level 3 先跑特征模型，LLM 收缩到纯长尾；
     *  服务端默认开启，旧设置文件缺失该字段时按开启处理） */
    l3Enabled: true,
    /** 各层启用状态是否至少成功同步过一次（false = 仍是占位默认值，状态条须显示「状态未知」而非误导性的未启用/未配置） */
    engineStatusKnown: false,
    /** 成功同步过、但最近一次刷新失败（当前展示的是上次已知值，非实时） */
    engineStatusOutdated: false,
    /** 预览高亮联动：待定位的错误下标（-1 = 无） */
    focusErrorIndex: -1,
    /** 预览高亮联动：递增序号（重复点击同一片段也能重新触发滚动定位） */
    focusErrorNonce: 0,
    /** 检测历史自动刷新：detect / detectLlm / analyze 成功后递增（HistoryPanel 监听此值） */
    historyNonce: 0,
    /** 反思流程导航请求：「到规则面板查看 / 重训练」建议触发（App.vue 监听并切换视图） */
    navView: null as 'workspace' | 'rules' | 'knowledge' | 'settings' | 'evolution' | 'eval' | 'access' | null,
    navNonce: 0,
    /** 进化中心 tab 级导航：反思「执行建议」成功后跳到「训练」tab 查看作业结果；
     *  测评中心「厂商评测」→ 进化中心「端点管理」也走这里
     *  （App.vue 不感知；EvolutionCenter 监听 navTabNonce 切换 activeTab，消费后清空） */
    navTab: null as 'reflect' | 'train' | 'contribution' | 'providers' | null,
    navTabNonce: 0,
    /** 本次检测各阶段计时（detect / detectLlm / analyze 成功后保存；
     *  ResultsPanel 据此渲染「本次管线」摘要：哪些层实际跑了 / 各层耗时） */
    timings: null as DetectTimings | null,
    /** 分阶段进度条实时状态（header 下方 StageProgress 组件数据面）：
     *  beginDetect 起新 id + 开始跟踪；finishDetect 收尾；Web 端轮询 / 桌面端事件推送 */
    progress: {
      id: '',
      active: false,
      stages: [] as StageView[],
      events: [] as StageEvent[],
      finished: false,
      /** 检测被取消 / 出错且未收到 End 事件 */
      canceled: false,
      /** 缓存 / 历史命中：无阶段事件，瞬时返回 */
      instant: false,
      totalMs: null as number | null,
      startedAt: 0,
      /** 发起时的检查模式（StageProgress 据此区分 LLM 层语义：标准模式是
       *  可选增强层，深度扫描是必需层）；0 = 尚未发起 */
      level: 0,
    },
    llm: {
      loading: false,
      explanation: '',
      exercises: '',
      meta: null,
      fallback: false,
    } as LlmExplainState,
    /** 句级「待复查」条目的 LLM 复查状态（key = errors 下标）：
     *  loading 进行中 / clean 已复查无错 / error 失败原因可重试；
     *  复查有发现时条目合流成可操作项，该键移除（其余键随 splice 平移） */
    verdictRecheck: {} as Record<
      number,
      { state: 'loading' | 'clean' | 'error'; msg?: string }
    >,
    /** 「复查全部」批量态（ErrorList 汇总条按钮）：running = 串行批量在飞；
     *  done/total = 已送检句数 / 发起时待送句数（按钮进度文案用） */
    recheckAll: { running: false, done: 0, total: 0 },
    /** 结果快照：检测成功时的 text / lang（resultsStale 判定基准；null = 尚无结果） */
    resultText: null as string | null,
    resultLang: '',
    /** 结果版本号：每次检测成功 +1（ResultsPanel 仅在版本变化时自动切 tab，不打断手动浏览） */
    resultsVersion: 0,
    /** 最近一次检测动作（错误 alert「重试」按钮重放用；null = 无可重放动作） */
    lastDetectKind: null as 'analyze' | 'detect' | 'detectLlm' | null,
    /** 逐错误 LLM 讲解：目标下标 + 请求序号（Attribution 卡片「讲解」按钮 → ResultsPanel 切 tab → LlmExplain 触发） */
    explainIndex: 0,
    explainNonce: 0,
    /** 忽略态（本轮中性处置）：key = analyzed / errors 下标（两者 1:1 对齐）。
     *  忽略 = 不发反馈、不触发反思、不作负样本，仅本轮折叠卡片并退出待处理计数；
     *  clearResults（新检测 / 换文本）即清空（11-24 设计批准：results-actions R03/R04） */
    ignored: {} as Record<number, true>,
    /** 已落定反馈（采纳 / 放弃成功）下标镜像：归因 / 讲解页签据此隐藏「忽略」钮 */
    feedbackDoneByIndex: {} as Record<number, true>,
    /** 请求切到「错误归因」页签（AI 讲解页签「忽略」后回看折叠态；nonce 递增触发） */
    showAttributionNonce: 0,
    /** 设置页锚点（PipelineStatus 点击 → 设置页滚动定位并高亮对应卡片） */
    settingsAnchor: '',
    /** 「替换为修正文本」应用前的文本快照（撤销用；null = 无可撤销动作） */
    applySnapshot: null as string | null,
    }
  },
  getters: {
    /** 展示用语言列表：后端不可达时回退默认文案（卡片标题行语言切换器与正文管线提示共用） */
    displayLangs(): LanguageInfo[] {
      return this.languages.length > 0 ? this.languages : FALLBACK_LANGS
    },
    /** 「检测 + 归因」按钮是否正在执行（执行中显示 loading；其余检测按钮应禁用） */
    isAnalyzing(): boolean {
      return this.detectKind === 'analyze'
    },
    /** 「深度重查」按钮是否正在执行（执行中显示 loading；其余检测按钮应禁用） */
    isDetectingLlm(): boolean {
      return this.detectKind === 'detectLlm'
    },
    /** 结果是否已过期：检测后文本被编辑 / 语言被切换（结果展示区据此提示并降级高亮） */
    resultsStale(): boolean {
      return this.resultText !== null && (this.text !== this.resultText || this.lang !== this.resultLang)
    },
    /** 是否存在可应用的修正（「复制修正全文 / 替换为修正文本」按钮显示条件） */
    hasCorrections(): boolean {
      return this.errors.some((e) => e.correction != null)
    },
    /** 对当前文本应用全部修正后的全文（与服务端 apply_corrections 同构，lib/correct.ts） */
    correctedText(): string {
      return applyCorrections(this.text, this.errors)
    },
  },
  actions: {
    /** 拉取语言 / 引擎元信息（GET /gec/languages 或 invoke('languages')） */
    async loadLanguages() {
      try {
        this.languages = await api.listLanguages()
      } catch {
        // 拉取失败时保持空列表，Editor 会回退到默认文案
      }
    },
    /** 拉取依赖服务状态快照（GET /gec/deps；失败静默，面板下次进入时重拉） */
    async loadDeps() {
      try {
        this.deps = (await api.listDeps()).items
      } catch {
        // 后端不支持 /gec/deps（旧版）时保持空，面板与 chip 不渲染
      }
      // 有服务在拉起中：隔 4s 重拉直到落定（封顶 150 次≈ 10 分钟，防服务卡在拉起态时无限轮询）
      if (this.depsPollTimer) clearTimeout(this.depsPollTimer)
      this.depsPollTimer = null
      if (this.deps.some((d) => d.state === 'starting') && this.depsPollTries < 150) {
        this.depsPollTries += 1
        this.depsPollTimer = setTimeout(() => {
          this.depsPollTimer = null
          void this.loadDeps()
        }, 4000)
      } else if (!this.deps.some((d) => d.state === 'starting')) {
        this.depsPollTries = 0
      }
    },
    /** 把一份服务端设置快照同步进各层启用状态（loadSettings / refreshEngineStatus 共用；
     *  成功即视为状态已知，并清除「上次同步失败」标记） */
    syncEngineStatus(s: AppSettings) {
      this.decisionEnabled = !!s.decision?.enabled
      this.llmEnabled = !!s.llm?.enabled
      this.embeddingConfigured = !!s.embedding?.endpoint
      this.knowledgeLlmGate = !!s.knowledge_status?.llm_gate
      this.knowledgeCounts = {
        zh: s.knowledge_status?.zh ?? 0,
        en: s.knowledge_status?.en ?? 0,
        ja: s.knowledge_status?.ja ?? 0,
      }
      // 旧服务端 / 旧设置文件缺失 l3 字段时按默认开启处理
      this.l3Enabled = s.l3?.enabled ?? true
      this.engineStatusKnown = true
      this.engineStatusOutdated = false
    },
    /** 拉取设置并同步检测管线各层启用状态（「检查模式」状态标签 + 检测管线提示用） */
    async loadSettings() {
      try {
        this.syncEngineStatus(await api.getSettings())
      } catch {
        // 拉取失败：占位默认值不能冒充真实状态，状态条按「状态未知」展示
        this.engineStatusOutdated = true
      }
    },
    /** 从服务端重新校验检测管线各层启用状态（切回检测页 / 发起检测前 / 标签页回到前台 /
     *  设置变更后调用，保证状态标签与服务端真实状态一致；
     *  返回刷新后的决策模型状态，拉取失败返回 null 并标记「上次同步失败」） */
    async refreshEngineStatus(): Promise<boolean | null> {
      try {
        this.syncEngineStatus(await api.getSettings())
        return this.decisionEnabled
      } catch {
        this.engineStatusOutdated = true
        return null
      }
    },
    /** 清空全部检测 / 归因 / 讲解结果（新检测开始 / 语言切换 / 历史载入 / 替换修正文本时调用） */
    clearResults() {
      this.errors = []
      this.analyzed = []
      this.timings = null
      this.layers = null
      this.quality = null
      this.detectCompleted = false
      this.fromHistory = false
      this.fromCache = false
      this.decisionAbstained = false
      this.llmConfirmedClean = false
      this.focusErrorIndex = -1
      this.ignored = {}
      this.feedbackDoneByIndex = {}
      this.resultText = null
      this.resultLang = ''
      this.verdictRecheck = {}
      this.recheckAll = { running: false, done: 0, total: 0 }
      this.channel.status = 'off'
      this.channel.last = null
      this.channel.note = ''
      this.channel.confirmDocKey = ''
      this.resetLlm()
    },
    /** 「待复查」句级条目的 LLM 复查（ErrorList 卡片按钮）：对该句字节区间做
     *  定向 LLM 复查。有发现 → 替换该 verdict 项成具体可操作条目（共识 =
     *  决策模型 + AI 复查）；无发现 → 标「已复查·无错」（大概率是句级误报，
     *  放弃即反馈数据）；失败 → 展示原因可重试 */
    async recheckVerdict(i: number, fromBatch = false) {
      const e = this.errors[i]
      if (!e) return
      // 批量「复查全部」在飞时拒绝用户点选的单句复查：两路并发 splice/键平移会
      // 互相错位。fromBatch = 批量循环自己的内部调用，必须放行（否则整批空转）
      if (this.recheckAll.running && !fromBatch) return
      // 检测后文本被编辑过：span 坐标已失效，拒绝而非错检
      if (this.resultsStale) {
        this.verdictRecheck[i] = {
          state: 'error',
          msg: '检测后文本已编辑，句子定位已失效，请重新检测',
        }
        return
      }
      this.verdictRecheck[i] = { state: 'loading' }
      try {
        const found = await api.llmRecheck(this.lang, this.resultText ?? this.text, [
          e.span[0],
          e.span[1],
        ])
        if (found.length === 0) {
          this.verdictRecheck[i] = { state: 'clean' }
          return
        }
        const merged = found.map((f) => ({
          ...f,
          source: 'llm',
          // verdict 项来自决策模型的句级判断，复查层再确认 → 多层共识
          also_found_by: Array.from(new Set(['decision', ...(f.also_found_by ?? [])])),
        }))
        this.errors.splice(i, 1, ...merged)
        // analyzed 里的 error 是另一份引用（analyze 流），必须同步 splice，
        // 否则归因面 / 采纳与检测结果错位
        if (this.analyzed.length > 0) {
          this.analyzed.splice(i, 1, ...merged.map((error) => ({ error, attribution: null })))
        }
        // 本条退出复查面；后续键随 splice 平移，避免错位到其他卡片
        const shift = merged.length - 1
        const remapped: Record<number, { state: 'loading' | 'clean' | 'error'; msg?: string }> = {}
        for (const [k, v] of Object.entries(this.verdictRecheck)) {
          const ki = Number(k)
          if (ki === i) continue
          remapped[ki > i ? ki + shift : ki] = v
        }
        this.verdictRecheck = remapped
      } catch (err) {
        this.verdictRecheck[i] = { state: 'error', msg: errMsg(err) }
      }
    },
    /** 「复查全部」（ErrorList 汇总条）：把所有还没有复查记录的句级「待复查」
     *  条目逐句送 LLM 复查。串行执行且每轮现取 store.errors 下标——合流后的
     *  splice 键平移即时生效，无需预先快照；已有记录（loading/clean/error）的
     *  句子不重复送，失败即停（失败条目卡片上有「重试复查」，其余无记录的
     *  句子再点一次即可继续）；标准模式拿不准的句子多时免逐条点选 */
    async recheckAllVerdicts() {
      if (this.recheckAll.running) return
      // 单句复查在飞：其合流与本批并发会错位，等它落定后再发起
      if (Object.values(this.verdictRecheck).some((v) => v.state === 'loading')) return
      const total = this.errors.filter((e, i) => isVerdictOnly(e) && !this.verdictRecheck[i]).length
      this.recheckAll = { running: true, done: 0, total }
      try {
        for (let guard = 0; guard <= total; guard++) {
          if (this.resultsStale) break
          const i = this.errors.findIndex(
            (e, idx) => isVerdictOnly(e) && !this.verdictRecheck[idx],
          )
          if (i < 0) break
          await this.recheckVerdict(i, true)
          this.recheckAll.done += 1
          // 失败即停：多为 LLM 不可用/限流，连送只会刷一片同样的错
          if (this.verdictRecheck[i]?.state === 'error') break
        }
      } finally {
        this.recheckAll.running = false
      }
    },
    /** 三个检测动作的统一入口：重置状态 + 启动中止控制器 */
    beginDetect(kind: 'analyze' | 'detect' | 'detectLlm') {
      this.loading = true
      this.detectKind = kind
      this.errorMsg = ''
      this.clearResults()
      detectController = new AbortController()
      // 新检测：生成本次进度 id（随 X-Progress-Id / invoke 参数下发，事件按此过滤）
      this.progress = {
        id: `p_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`,
        active: true,
        stages: [],
        events: [],
        finished: false,
        canceled: false,
        instant: false,
        totalMs: null,
        startedAt: Date.now(),
        level: this.level,
      }
      this.startProgressTracking()
      // 发起检测前同步一次各层启用状态：状态条不能一直停在进页时的快照；
      // 不阻塞检测本身，失败由 outdated 标记显式呈现
      void this.refreshEngineStatus()
    },
    finishDetect() {
      this.stopProgressTracking()
      if (!this.progress.finished) {
        // 未收到 End（取消 / 出错）：未落定阶段标为已中断
        this.progress.finished = true
        this.progress.canceled = true
        this.progress.totalMs = Math.max(0, Date.now() - this.progress.startedAt)
        this.progress.stages = markStagesCanceled(this.progress.stages)
      }
      this.progress.active = false
      this.loading = false
      this.detectKind = null
      detectController = null
    },
    /** 检测成功收尾：若事件滞后于响应（或桌面端事件丢失），用 timings 合成完成视图 */
    settleProgress(timings?: DetectTimings | null, fromHistory?: boolean) {
      const p = this.progress
      if (!p.active) return
      if (fromHistory && p.stages.length === 0) p.instant = true
      if (!p.finished) {
        p.finished = true
        p.totalMs = timings?.total_ms ?? Math.max(0, Date.now() - p.startedAt)
        if (p.stages.length === 0 && timings && !fromHistory) p.stages = stageViewsFromTimings(timings)
      }
    },
    /** 主动收起进度摘要（组件不再自动淡出；保留给后续手动入口，新检测也会直接重建条目） */
    dismissProgress() {
      this.progress.active = false
      this.progress.finished = false
      this.progress.id = ''
    },
    startProgressTracking() {
      this.stopProgressTracking()
      // Web 端：轻量轮询事件快照（180ms）；桌面端事件经 detect:stage 直达，无需轮询
      if (isTauri) return
      progressTimer = window.setInterval(() => {
        if (this.progress.active) void this.pollProgress()
      }, 180)
    },
    stopProgressTracking() {
      if (progressTimer !== undefined) {
        clearInterval(progressTimer)
        progressTimer = undefined
      }
    },
    async pollProgress(force = false) {
      const p = this.progress
      if (!p.id) return
      if (!force && progressPolling) return
      const seq = ++pollSeq
      progressPolling = true
      try {
        const r = await api.detectProgress(p.id)
        // 更新一轮已发起 / 新一轮检测已接管 / 本次已取消落定：陈旧响应不得落库，
        // 否则在途轮询会把已标「中断」的阶段复活成进行中
        if (seq !== pollSeq || this.progress.id !== p.id || this.progress.canceled) return
        // 事件快照落库：数据流视图（applyFlowEvents）与层视图同源派生，不另设状态
        this.progress.events = r.events
        const v = applyStageEvents(r.events)
        if (v.stages.length || !this.progress.finished) this.progress.stages = v.stages
        if (r.finished || v.finished) {
          this.progress.finished = true
          if (v.totalMs != null) this.progress.totalMs = v.totalMs
          if (r.events.length === 0) this.progress.instant = true
        }
      } catch {
        /* 轮询瞬时失败：下个 tick 重试 */
      } finally {
        progressPolling = false
      }
    },
    /** 桌面端 detect:stage 事件入口（App.vue 订阅后转发；按本次 id 过滤） */
    onStageEvent(payload: unknown) {
      const p = payload as { progress_id?: string; event?: StageEvent }
      if (!p?.event || p.progress_id !== this.progress.id || !this.progress.active) return
      this.progress.events.push(p.event)
      const v = applyStageEvents(this.progress.events)
      this.progress.stages = v.stages
      if (v.finished) {
        this.progress.finished = true
        this.progress.totalMs = v.totalMs
      }
    },
    /** 检测成功后快照结果基准（resultsStale 判定用） */
    snapshotResult() {
      this.resultText = this.text
      this.resultLang = this.lang
    },
    async detect(opts?: { refresh?: boolean }) {
      this.beginDetect('detect')
      try {
        // 分类过滤为前端展示层行为（ErrorList 即时过滤），不再下发 category 参数
        const res = await api.detect(this.lang, this.text, undefined, this.level, false, {
          signal: detectController?.signal,
          progressId: this.progress.id,
          refresh: opts?.refresh,
        })
        if (detectController?.signal.aborted) return // 已取消：结果到达也直接丢弃
        this.errors = res.errors
        this.decisionAbstained = !!res.decision_abstained
        this.fromHistory = !!res.from_history
        this.fromCache = !!res.from_cache
        this.llmConfirmedClean = !!res.llm_confirmed_clean
        this.layers = res.layers ?? null
        this.quality = res.quality ?? null
        this.timings = res.timings ?? null
        this.settleProgress(res.timings, !!(res.from_history || res.from_cache))
        // 最后一批阶段事件（知识召回→End）可能晚于响应前的最后一次轮询：补拉一次
        if (!isTauri) await this.pollProgress(true)
        this.snapshotResult()
        this.detectCompleted = true
        this.resultsVersion += 1
        this.historyNonce += 1
        void this.maybeRunChannel()
      } catch (e) {
        if (!isCancelError(e) && !detectController?.signal.aborted) this.errorMsg = errMsg(e)
      } finally {
        this.finishDetect()
      }
    },
    /** 深度重查（force_llm 强制兜底）：规则 + 决策模型完成后，无条件对全文跑一次 LLM 兜底 */
    async detectLlm() {
      this.beginDetect('detectLlm')
      try {
        // 分类过滤为前端展示层行为（ErrorList 即时过滤），不再下发 category 参数
        const res = await api.detect(this.lang, this.text, undefined, this.level, true, {
          signal: detectController?.signal,
          progressId: this.progress.id,
        })
        if (detectController?.signal.aborted) return
        this.errors = res.errors
        this.decisionAbstained = !!res.decision_abstained
        this.llmConfirmedClean = !!res.llm_confirmed_clean
        this.layers = res.layers ?? null
        this.quality = res.quality ?? null
        this.timings = res.timings ?? null
        this.settleProgress(res.timings)
        if (!isTauri) await this.pollProgress(true)
        this.snapshotResult()
        this.detectCompleted = true
        this.resultsVersion += 1
        this.historyNonce += 1
        void this.maybeRunChannel()
      } catch (e) {
        if (!isCancelError(e) && !detectController?.signal.aborted) this.errorMsg = errMsg(e)
      } finally {
        this.finishDetect()
      }
    },
    /** 画像 / 错题本挂在会话上：无会话 ID 时本地生成
     *  （PUT profile / GET session / POST feedback 各端点都会自动建档） */
    ensureSessionId(): string {
      if (!this.sessionId) {
        this.sessionId = `s_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`
      }
      return this.sessionId
    },
    // ─── 生产外部审校渠道（第五批；本地级联保持第一优先，渠道只后台补充） ───
    /** 检测成功后钩子：渠道开启时后台发起；首屏只等本地（时延零变化） */
    async maybeRunChannel() {
      if (isTauri || !this.text.trim()) return
      if (!this.channel.settings) {
        try {
          this.channel.settings = await api.providersChannelGet()
        } catch {
          return // 旧服务端无渠道路由：静默，本地链路零影响
        }
      }
      const cs = this.channel.settings
      if (!cs.enabled || cs.endpoints.length === 0) {
        this.channel.status = 'off'
        return
      }
      // 批 = 本文档：首次实调需 P01 显式授权，同批后续不再拦
      const key = `${this.lang}|${this.text.length}|${this.text.slice(0, 64)}|${this.text.slice(-32)}`
      if (!channelApprovedDocs.has(key)) {
        this.channel.confirmDocKey = key
        return
      }
      await this.runChannelPass()
    },
    /** P01 确认：授权本批并发起 */
    async confirmChannel() {
      const key = this.channel.confirmDocKey
      this.channel.confirmDocKey = ''
      channelApprovedDocs.add(key)
      await this.runChannelPass()
    },
    /** P01 取消：本批不外呼 */
    cancelChannel() {
      this.channel.confirmDocKey = ''
      this.channel.status = 'off'
    },
    /** R01/R02：已出本地结果后的一轮后台外呼 + 服务端融合；任何渠道侧问题只降级（E1–E5） */
    async runChannelPass() {
      if (this.channel.status === 'running' || !this.text.trim()) return
      this.channel.status = 'running'
      this.channel.note = ''
      try {
        const res = await api.providersChannelRun({
          lang: this.lang,
          text: this.text,
          local_errors: this.errors,
        })
        // 外部回包期间用户已改文本/发起新检测：丢弃本次融合
        if (this.resultsStale) return
        this.channel.last = res
        this.errors = res.merged
        this.channel.status = 'done'
        this.resultsVersion += 1
      } catch (e) {
        // E1/E3/E5：渠道侧问题不改本地结论，横幅点名原因
        this.channel.last = null
        this.channel.status = 'blocked'
        this.channel.note = errMsg(e)
      }
    },
    async analyze(sessionId?: string) {
      this.beginDetect('analyze')
      try {
        const res = await api.analyze(this.lang, this.text, sessionId, this.level, {
          signal: detectController?.signal,
          progressId: this.progress.id,
        })
        if (detectController?.signal.aborted) return
        this.analyzed = res.errors
        this.errors = this.analyzed.map((a) => a.error)
        this.decisionAbstained = !!res.decision_abstained
        this.fromHistory = !!res.from_history
        this.fromCache = !!res.from_cache
        this.llmConfirmedClean = !!res.llm_confirmed_clean
        this.layers = res.layers ?? null
        this.quality = res.quality ?? null
        this.timings = res.timings ?? null
        this.settleProgress(res.timings, !!(res.from_history || res.from_cache))
        if (!isTauri) await this.pollProgress(true)
        this.snapshotResult()
        this.detectCompleted = true
        this.resultsVersion += 1
        this.historyNonce += 1
      } catch (e) {
        if (!isCancelError(e) && !detectController?.signal.aborted) this.errorMsg = errMsg(e)
      } finally {
        this.finishDetect()
      }
    },
    /** 检测后自动反馈 */
    /** 取消进行中的检测：Web 端中止请求；桌面端 invoke 无法中断 → 语义为「结果到达后丢弃」 */
    cancelDetect() {
      detectController?.abort()
    },
    /** 重放最近一次检测动作（错误提示区「重试」按钮） */
    retryLast() {
      switch (this.lastDetectKind) {
        case 'analyze':
          void this.analyze(this.sessionId || undefined)
          break
        case 'detect':
          void this.detect()
          break
        case 'detectLlm':
          void this.detectLlm()
          break
      }
    },
    /** 载入文本到工作区（历史「载入 / 载入并重新检测」用）；清空旧结果 */
    loadText(text: string, lang?: string) {
      this.text = text
      if (lang) this.lang = lang
      this.clearResults()
    },
    /** 逐错误 LLM 讲解：请求对第 index 条归因结果生成讲解
     *  （ResultsPanel 监听 explainNonce 切到「LLM 个性化讲解」tab，LlmExplain 触发生成） */
    requestExplain(index: number) {
      this.explainIndex = index
      this.explainNonce += 1
    },
    resetLlm() {
      this.llm = { loading: false, explanation: '', exercises: '', meta: null, fallback: false }
    },
    /** 忽略某条（归因 / 讲解页签）：仅翻转本地标记，不调任何反馈端点；
     *  撤销与「恢复全部」共用同一标记（design-flow results-actions R03） */
    ignoreError(index: number) {
      this.ignored[index] = true
    },
    restoreError(index: number) {
      delete this.ignored[index]
    },
    restoreAllIgnored() {
      this.ignored = {}
    },
    /** AI 讲解页签「忽略」→ ResultsPanel 切到错误归因（R02→R03：回看折叠 chip） */
    requestShowAttribution() {
      this.showAttributionNonce += 1
    },
    /** 预览高亮联动：请求右侧结果面板滚动定位到指定错误（nonce 递增触发） */
    focusError(index: number) {
      this.focusErrorIndex = index
      this.focusErrorNonce += 1
    },
    /** 撤销「替换为修正文本」：恢复应用前快照（Edit 菜单「撤销应用全部修正」⌥⌘Z /
     *  非编辑区全局 ⌘Z）。无快照 = false（调用方据此提示） */
    undoApply(): boolean {
      if (this.applySnapshot === null) return false
      this.text = this.applySnapshot
      this.applySnapshot = null
      return true
    },
    /** 反思流程导航：请求切换到指定顶层视图（检测工作区 / 规则管理 / 设置 / 进化中心）；
     *  anchor 仅对 settings 有效：设置页滚动定位并高亮对应卡片（PipelineStatus 点击直达） */
    /** 刷新全局复习队列到期数（导航徽章；静默失败保持原值，非阻断） */
    async refreshReviewDue() {
      try {
        this.reviewDue = (await api.listGlobalReviewQueue()).length
      } catch {
        /* 徽章取数失败不影响主流程 */
      }
    },
    requestNav(view: 'workspace' | 'rules' | 'knowledge' | 'settings' | 'evolution' | 'eval' | 'access', anchor?: string) {
      this.navView = view
      this.settingsAnchor = anchor ?? ''
      this.navNonce += 1
    },
    /** 能力位开关（设置页「工作场景与角色」/ 引导 / 深链解锁共用）：更新即持久化 */
    setCap(key: keyof Caps, value: boolean) {
      this.caps = { ...this.caps, [key]: value }
      saveCaps(this.caps)
    },
    /** 进化中心 tab 级导航：请求切换到指定 tab（反思 / 训练 / 贡献与轮次 / 端点管理） */
    requestNavTab(tab: 'reflect' | 'train' | 'contribution' | 'providers') {
      this.navTab = tab
      this.navTabNonce += 1
    },
    /** LLM 个性化讲解（非流式）；LLM 未配置（503/502）时回退静态建议 */
    async explain(index: number) {
      const item = this.analyzed[index]
      if (!item) return
      this.llm = { loading: true, explanation: '', exercises: '', meta: null, fallback: false }
      try {
        const res = await api.explain({
          lang: this.lang,
          error_type: item.error.error_type,
          attribution: item.attribution?.attribution,
          cefr: item.attribution?.cefr,
          session_id: this.sessionId || undefined,
          target_language: this.targetLanguage || undefined,
        })
        if (res === null) {
          this.llm.fallback = true
          return
        }
        this.llm.explanation = res.explanation
        this.llm.exercises = res.exercises
        this.llm.meta = {
          model: res.model,
          template: res.template,
          template_version: res.template_version,
        }
      } catch (e) {
        this.errorMsg = errMsg(e)
      } finally {
        this.llm.loading = false
      }
    },
    /** LLM 个性化讲解（SSE 流式，逐 token 更新）；未配置时回退静态建议 */
    async explainStream(index: number) {
      const item = this.analyzed[index]
      if (!item) return
      this.llm = { loading: true, explanation: '', exercises: '', meta: null, fallback: false }
      try {
        const ok = await api.explainStream(
          {
            lang: this.lang,
            error_type: item.error.error_type,
            attribution: item.attribution?.attribution,
            cefr: item.attribution?.cefr,
            session_id: this.sessionId || undefined,
            target_language: this.targetLanguage || undefined,
          },
          {
            onMeta: (meta) => {
              this.llm.meta = meta
            },
            onToken: (token) => {
              this.llm.explanation += token
            },
            onDone: (done) => {
              this.llm.explanation = done.explanation || this.llm.explanation
              this.llm.exercises = done.exercises
            },
          },
        )
        if (ok === null) {
          this.llm.fallback = true
        }
      } catch (e) {
        this.errorMsg = errMsg(e)
      } finally {
        this.llm.loading = false
      }
    },
    async fetchTables() {
      this.tables = await api.listTables()
    },
    async fetchTable(lang: string) {
      this.activeLang = lang
      const view = await api.getTable(lang)
      try {
        this.tableDraft = JSON.stringify(JSON.parse(view.raw), null, 2)
      } catch {
        this.tableDraft = view.raw
      }
    },
    async saveTable() {
      this.tableStatus = ''
      try {
        const meta = await api.putTable(this.activeLang, this.tableDraft)
        this.tableStatus = `已保存 ${meta.lang} 决策表（${meta.updated_at}）`
        await this.fetchTables()
      } catch (e) {
        this.tableStatus = `保存失败：${errMsg(e)}`
      }
    },
  },
})
