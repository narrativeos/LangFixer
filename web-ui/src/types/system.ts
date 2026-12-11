// 前端类型（与 shared-model 对齐）：语言元信息 / 运行时设置 / 依赖 / 备份
// 由 src/types.ts 门面统一重导出；新增类型放对域模块。

/** 语言 / 引擎元信息（GET /gec/languages；桌面端：invoke('languages')）
 *  前端语言切换器据此展示真实引擎信息，避免与后端实际能力不一致 */
export interface LanguageInfo {
  lang: string
  name: string
  /** NLP 主路径服务（如「HanLP 英文（分词 + POS）」） */
  nlp_service: string
  /** 引擎类型（rule / statistical / llm） */
  engine: string
}

// ─── 运行时设置（GET/PUT /gec/settings） ───

/** LLM 参数（GET /gec/settings → llm） */
export interface LlmSettingsView {
  base_url: string
  api_key: string
  model: string
  timeout_secs: number
  /** 提示词模板目录（等价环境变量 LLM_PROMPTS_DIR） */
  prompts_dir: string
  /** 思考模式开关（false = 缺省，检测链路请求显式关闭服务端思考） */
  thinking: boolean
  /** true = LLM 已配置（api_key 非空） */
  enabled: boolean
}

/** LLM 请求模式（固定默认：前端用流式，外部 API 用非流式） */
export interface LlmModes {
  frontend: string
  external_api: string
}

/** 纠错模型预设视图（GET /gec/settings `models`；设置界面「纠错模型」选择器列表） */
export interface ModelView {
  /** 预设 id（`prompts/models.json`；如 `generic` / `cec4` / `cec3`） */
  id: string
  /** 展示名 */
  name: string
  /** 输出格式（`json` / `plain`） */
  output_format: string
  /** 是否启用（选择器仅列 enabled 条目） */
  enabled: boolean
}

/** 决策模型（vegaml）层参数（GET /gec/settings → decision） */
export interface DecisionSettings {
  /** 决策模型服务地址（如 http://127.0.0.1:4804） */
  endpoint: string
  /** vegaml 模型名 */
  model: string
  /** 请求超时（秒） */
  timeout_secs: number
  /** 弃权阈值：has_error_prob 低于该值视为无错误 */
  abstain_threshold: number
  /** true = 决策层已启用（zh v2 双头门控达标后默认开启，EVOLUTION #11.19 补五；
   *  设置界面「决策模型」卡片可开关） */
  enabled: boolean
  /** 配置生效来源（审计 F7）：settings_file（设置文件）> env（环境变量 GEC_DEC_*）
   *  > default（内置默认） */
  config_source?: 'settings_file' | 'env' | 'default'
}

/** L3 特征模型层参数（GET /gec/settings → l3；三期：level 3 先跑特征模型，LLM 收缩到纯长尾） */
export interface L3Settings {
  /** 特征模型服务地址（如 http://127.0.0.1:4806） */
  endpoint: string
  /** 模型名（微调后为 checkpoint 名） */
  model: string
  /** 请求超时（秒） */
  timeout_secs: number
  /** 弃权阈值：概率灰区上界；灰区 / 服务不可用时 LLM 长尾兜底 */
  abstain_threshold: number
  /** true = 特征模型层已启用（默认开启；GEC_L3_ENABLED=0/false 或设置界面可关闭） */
  enabled: boolean
}

/** ⑤ 流畅性复核通道视图（GET /gec/settings → fluency；2026-12-12 生产默认启用；
 *  旧服务端可能缺失，用前先判空；只读：开关 / 边际经环境变量调整） */
export interface FluencySettings {
  /** 通道开关（GEC_FLUENCY_ENABLED，缺省开） */
  enabled: boolean
  /** 定案边际（nat，GEC_FLUENCY_MARGIN 或试验校准缺省 1.0） */
  margin: number
  /** 打分生效端点（GEC_FLUENCY_ENDPOINT 覆盖 > 主判臂） */
  endpoint: string
  model: string
}


/** GET /gec/settings 响应 */
export interface AppSettings {
  hanlp_endpoint: string
  llm: LlmSettingsView
  llm_modes: LlmModes
  /** 当前选中的纠错模型预设 id（`prompts/models.json` 注册表；缺省 `generic`） */
  llm_model_id: string
  /** ③ 自动双判开关（影子臂并行判 + 判定落库） */
  llm_dual_judge: boolean
  /** 双判影子臂预设 id（旧配置兼容：显式端点字段为空时按此预设解析） */
  llm_dual_model_id: string
  /** 双判影子臂端点 Base URL（展示生效值；空 = 预设解析不出端点，双判跳过） */
  llm_dual_base_url?: string
  /** 双判影子臂模型名（同上） */
  llm_dual_model?: string
  /** 双判影子臂 API Key（空 = 运行时复用主判密钥） */
  llm_dual_api_key?: string
  /** 可用纠错模型预设列表（「纠错模型」选择器；仅含 enabled 条目） */
  models: ModelView[]
  /** 离线模式（等价环境变量 GEC_OFFLINE=1）：检测器仅用本地规则，跳过远端 NLP 服务 */
  offline_mode: boolean
  /** 决策表目录（等价环境变量 GEC_TABLES_DIR） */
  tables_dir: string
  /** 规则词表目录（等价环境变量 GEC_LEXICONS_DIR；zh/en/ja 共用） */
  lexicons_dir: string
  /** 决策模型（vegaml）层参数 */
  decision: DecisionSettings
  /** L3 特征模型层参数（三期：level 3 先跑特征模型，LLM 收缩到纯长尾） */
  l3?: L3Settings
  /** 嵌入引擎配置（向量召回用；未配置时召回静默禁用） */
  embedding: EmbeddingConfig
  /** 载体（图片 / PDF / Word）审校设置（两端同一份定义：`media-flow`） */
  media?: MediaSettingsView
  /** 生产库每日备份：enabled = 设置愿望 ∧ launchd 实存态，installed = 实存态（仅 macOS 可装） */
  db_backup?: DbBackupView
  /** 知识层运行状态：短路门开关 + zh/en/ja 积累条数（旧服务端可能缺失，用前先判空） */
  knowledge_status?: KnowledgeStatusView
  /** ⑤ 流畅性复核通道（生产默认启用；只读展示，旧服务端可能缺失） */
  fluency?: FluencySettings
}

/** 知识层运行状态（GET /gec/settings.knowledge_status） */
export interface KnowledgeStatusView {
  /** ②.5 知识短路门是否开启（GEC_KNOWLEDGE_LLM_GATE=1） */
  llm_gate: boolean
  zh: number
  en: number
  ja: number
}


/** 生产库每日备份视图（GET /gec/settings.db_backup） */
export interface DbBackupView {
  /** 设置愿望原值：开关真实位置 */
  setting: boolean
  /** 真实可用态：设置开着且 launchd 任务实存 */
  enabled: boolean
  /** launchd 实存态（plist 在且已加载） */
  installed: boolean
  /** 备份目录（任务烘焙的绝对路径） */
  dest: string
}

/** 载体审校设置（`media_flow::settings::MediaSettings` 的设置面子集） */
export interface MediaSettingsView {
  /** 总开关（默认关闭：未开启时载体面板给出「为什么不能开工」） */
  enabled: boolean
  /** 默认工作模式：simple（零 CLI，只出清单/正误表）/ advanced（三家适配器，可回写） */
  mode: string
  /** 默认回写模式：overlay（决策 ①）/ comment / in_place / list_only */
  apply_mode: string
  /** job 工作目录根（空 = 相对当前目录的 media-jobs/；改目录需重启） */
  workdir: string
  /** A 档：读结构层（文字层 / 文本层 / docx run）——真值，默认开 */
  use_structure_layer: boolean
  /** B 档：多模态 LLM 视觉抽取（默认关） */
  use_vision: boolean
  /** C 档：本地 OCR（默认关；PdfCraft 内置 OCR 仅英文） */
  use_ocr: boolean
  /** 视觉档模型（空 = 复用 `llm.model`） */
  vision_model: string
  /** 检测响应级别（语义同 `/gec/detect` 的 level；默认 3 = 火力全开） */
  level: number
  /** 强制走 LLM 层（默认 true，与 level 3 同调） */
  force_llm: boolean
  /** 视觉 / OCR 抽取的最低置信度（低于此值只进列表不画框） */
  min_confidence: number
}

/** PUT /gec/settings 请求体（部分更新：仅提供要修改的字段） */
export interface UpdateSettingsBody {
  hanlp_endpoint?: string
  /** 当前选中的纠错模型预设 id（`prompts/models.json` 注册表；缺省 `generic`） */
  llm_model_id?: string
  /** ③ 自动双判开关 */
  llm_dual_judge?: boolean
  /** 双判影子臂预设 id（旧配置兼容） */
  llm_dual_model_id?: string
  /** 双判影子臂独立端点 Base URL（与影子模型成对；两者留空 = 沿用预设） */
  llm_dual_base_url?: string
  /** 双判影子臂独立模型名 */
  llm_dual_model?: string
  /** 双判影子臂独立 API Key（留空 = 复用主判密钥） */
  llm_dual_api_key?: string
  llm?: {
    base_url?: string
    api_key?: string
    model?: string
    timeout_secs?: number
    prompts_dir?: string
    /** 思考模式开关（后端已接受，见 settings.rs LlmSettings.thinking） */
    thinking?: boolean
  }
  offline_mode?: boolean
  /** 生产库每日备份开关：true 注册 launchd 任务，false 撤销；失败报错不落盘 */
  db_backup_enabled?: boolean
  tables_dir?: string
  lexicons_dir?: string
  decision?: {
    endpoint?: string
    model?: string
    timeout_secs?: number
    abstain_threshold?: number
    enabled?: boolean
  }
  l3?: {
    endpoint?: string
    model?: string
    timeout_secs?: number
    abstain_threshold?: number
    enabled?: boolean
  }
  embedding?: {
    endpoint?: string
    api_key?: string
    model?: string
    timeout_secs?: number
  }
  /** 载体（图片 / PDF / Word）审校设置（部分更新；两端同构） */
  media?: {
    enabled?: boolean
    mode?: string
    apply_mode?: string
    workdir?: string
    use_structure_layer?: boolean
    use_vision?: boolean
    use_ocr?: boolean
    vision_model?: string
    level?: number
    force_llm?: boolean
    min_confidence?: number
  }
}

/** 设置测试目标 */
export type SettingsTestTarget =
  | 'hanlp'
  | 'llm'
  | 'llm_dual'
  | 'decision'
  | 'l3'
  | 'embedding'
  | 'tables_dir'
  | 'lexicons_dir'
  | 'all'

/** POST /gec/settings/test 响应（桌面端 invoke('test_setting') 同构） */
export interface SettingsTestResult {
  target: string
  ok: boolean
  /** 结果说明（通过时为能力摘要，失败时为具体原因） */
  message: string
  /** 耗时（毫秒） */
  latency_ms: number
  /** 未探测的跳过（该层未启用）：不与「通过」混谈 */
  skipped?: boolean
  /** target = "all" 时：全部项目的逐项结果 */
  results?: SettingsTestResult[]
}

/** 依赖服务单项状态（GET /gec/deps；监督器探测 + 主动拉起结果） */
export interface DepStatus {
  id: string
  label: string
  endpoint: string
  /** pending 未探测 | ok 就绪 | starting 拉起中 | failed 不可用 | skipped 可选服务资源不足跳过 | off 设置关闭/未配置 */
  state: 'pending' | 'ok' | 'starting' | 'failed' | 'skipped' | 'off'
  /** 本机可拉起（loopback 地址 + 服务目录与 venv 存在） */
  managed: boolean
  /** 由监督器拉起（区别于外部已在跑） */
  auto: boolean
  reason?: string | null
  /** 拉不起来时的补救指引（是否有其他机器/资源可部署） */
  hint?: string | null
  latency_ms: number
}

export interface DepsSnapshot {
  updated_at: string
  items: DepStatus[]
}


/** 嵌入引擎配置（向量召回用；未配置 endpoint 时召回静默禁用） */
export interface EmbeddingConfig {
  endpoint: string
  api_key: string
  model: string
  timeout_secs: number
}
