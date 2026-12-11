//! 流畅性打分通道:LLM 端点教师强制 logP 差分,给纠错候选排序 / 灰区判定
//!
//! 背景(2026-12 n-gram 方向试验,见 `tools/ngram-trial/`):对接的 Qwen4-35B-A3B
//! 对「原文 vs 修正文」的整句对数概率差 Δ 有 89% 符号命中(CSCD+CSCDNS 共 1560
//! 对字/词替换句对),阈值 1.0 nat 时 86% 可纯查分定案、约 10% 才需要送 LLM 复查。
//! 本模块把该结论产品化:**不检测**(检测仍归规则/L3/决策层),只回答
//! 「这几个候选修正,哪个更顺、够不够自信」。
//!
//! 协议(与 `langfixer-llm` 同一 OpenAI 兼容端点):
//! `POST {endpoint}/completions`,请求
//! `{"model": …, "prompt": …, "max_tokens": 1, "echo": true, "logprobs": 3, "temperature": 0}`,
//! 对响应的 prompt 区间 token logprob 求和(丢弃末尾生成 token 与 None 值)。
//! **必须求和而非按 token 平均**:Qwen4 的 BPE 会因单字修改改变邻接切分
//! (「即要」两 token /「既要」一 token),均值口径有切分偏置;整句 logP 总和是
//! 切分无关量(试验实测修正前后 83% → 89% 命中)。
//!
//! 环境变量:
//! - `GEC_FLUENCY_ENDPOINT`:打分服务地址(缺省回落到 LLM 主端点 `LLM_BASE_URL`)
//! - `GEC_FLUENCY_MODEL`:模型名(缺省回落到 `LLM_MODEL`,再缺省 `generic`)
//! - `GEC_FLUENCY_API_KEY`:Bearer 密钥(缺省回落 `LLM_API_KEY`;本地端点可不设)
//! - `GEC_FLUENCY_TIMEOUT_SECS`:请求超时(缺省 60)
//! - `GEC_FLUENCY_MARGIN`:定案边际,nat(缺省 1.0,试验校准值)
//! - `GEC_FLUENCY_TABLE_PATH`:蒸馏标量表路径(LFTAB01;缺省 `$CARGO_MANIFEST_DIR/
//!   ../tools/distill-fluency/table/fluency_edits_v2.bin`,随仓库分发;`none` 显式关表)
//! - `GEC_FLUENCY_TABLE_ONLY`:1 = 查表独占——定案/剔错纯查分,灰区/落空仍走 ⑤ 复查路由,
//!   定案带不再调 35B 网关(缺省 0 = 灰区先查表、表判不了再走网关)
//!
//! 蒸馏标量表(2026-12-12 接入,表管线见 `tools/distill-fluency/README.md`):
//! 教师判断蒸馏成字级编辑上下文表([`TableScorer`]),表命中的定案带纯查分定案、
//! 不再调 35B 网关;灰区 / 表判不了的仍走 ⑤ 复查路由(路由不拆)。

use std::time::Duration;

use serde::Serialize;
use serde_json::json;

/// 定案边际缺省(nat;试验校准值,CSCDNS 1500 对 89% 命中口径)
pub const DEFAULT_MARGIN: f64 = 1.0;

/// ⑤ 通道生产开关:缺省**开**(2026-12-12 生产启用定案,A/B 见
/// `tools/rerank-vs-fluency/RESULTS.md`),`GEC_FLUENCY_ENABLED=0/false` 显式关闭。
/// 引擎门控与 API 层(是否随 level 1 挂 LLM 引擎)共用此判定。
pub fn enabled() -> bool {
    std::env::var("GEC_FLUENCY_ENABLED")
        .map(|v| v != "0" && v != "false")
        .unwrap_or(true)
}

/// 读 `GEC_FLUENCY_ENABLED` 显式关闭判定(值 == "0"/"false" 为关;未设/非法 = 开)。
/// 表侧开关(`GEC_FLUENCY_TABLE_ONLY` 等)与网关侧共用此解析惯例。
fn env_flag_off(name: &str) -> bool {
    std::env::var(name)
        .map(|v| v == "0" || v == "false")
        .unwrap_or(false)
}

/// 读 `GEC_FLUENCY_MARGIN` 覆盖值(nat,须 > 0);未设 / 非法 → [`None`]
/// (= 用 [`DEFAULT_MARGIN`] 试验校准值)。配置解析与 [`FluencyConfig::from_env`] 同口径。
pub fn env_margin() -> Option<f64> {
    std::env::var("GEC_FLUENCY_MARGIN")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
}

/// ⑤ 设置界面展示用的生效端点 / 模型(`GEC_FLUENCY_ENDPOINT / MODEL` 覆盖 >
/// 主 LLM 端点基线;api-server 与桌面端设置屏共用,避免两端实现漂移)
pub fn effective_endpoint_model(llm_base_url: &str, llm_model: &str) -> (String, String) {
    let env_set = |k: &str| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    (
        env_set("GEC_FLUENCY_ENDPOINT").unwrap_or_else(|| llm_base_url.to_string()),
        env_set("GEC_FLUENCY_MODEL").unwrap_or_else(|| llm_model.to_string()),
    )
}

/// 流畅性打分配置(环境变量驱动,回落主 LLM 端点)
#[derive(Debug, Clone, Serialize)]
pub struct FluencyConfig {
    /// 打分服务地址,如 `http://192.168.1.130:4000/v1`
    pub endpoint: String,
    /// 模型名(日志 / 元数据)
    pub model: String,
    /// Bearer 密钥(空 = 不带 Authorization 头)
    pub api_key: String,
    /// 请求超时
    pub timeout: Duration,
    /// 定案边际:nat。候选 Δ 超此值才建议采纳;也是「原文更顺」的反向阈值
    pub margin: f64,
}

impl FluencyConfig {
    /// 从环境变量构建(缺省回落 `LLM_BASE_URL` / `LLM_MODEL` / `LLM_API_KEY`)
    pub fn from_env() -> Self {
        let endpoint = std::env::var("GEC_FLUENCY_ENDPOINT")
            .or_else(|_| std::env::var("LLM_BASE_URL"))
            .unwrap_or_else(|_| "http://127.0.0.1:1234/v1".into());
        let model = std::env::var("GEC_FLUENCY_MODEL")
            .or_else(|_| std::env::var("LLM_MODEL"))
            .unwrap_or_else(|_| "generic".into());
        let api_key = std::env::var("GEC_FLUENCY_API_KEY")
            .or_else(|_| std::env::var("LLM_API_KEY"))
            .unwrap_or_default();
        let timeout = Duration::from_secs(
            std::env::var("GEC_FLUENCY_TIMEOUT_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|v| *v >= 5)
                .unwrap_or(60),
        );
        Self {
            endpoint,
            model,
            api_key,
            timeout,
            margin: env_margin().unwrap_or(DEFAULT_MARGIN),
        }
    }
}

/// 表路径缺省:仓库内 `tools/distill-fluency/table/fluency_edits_v2.bin`
/// (2026-12-12 扩容轮定稿:v1 留档不删,回退指 v1 即可;
/// 编译期取本 crate 目录,运行时以 `.../gec-core/..` 解析;`none` 显式关表)。
pub fn default_table_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tools/distill-fluency/table/fluency_edits_v2.bin")
}

/// 蒸馏标量表路径:`GEC_FLUENCY_TABLE_PATH`(值 `none` = 显式关表;
/// 未设 → [`default_table_path`])
pub fn table_path() -> std::path::PathBuf {
    match std::env::var("GEC_FLUENCY_TABLE_PATH") {
        Ok(v) if v.trim() != "none" && !v.trim().is_empty() => std::path::PathBuf::from(v.trim()),
        _ if std::env::var("GEC_FLUENCY_TABLE_PATH").is_ok() => std::path::PathBuf::new(),
        _ => default_table_path(),
    }
}

/// ⑤ 蒸馏标量表开关:`GEC_FLUENCY_TABLE_ENABLED=0/false` 显式关(惯例同
/// `GEC_FLUENCY_ENABLED`);缺省**开**(表随仓库分发,读取失败自动退化网关)。
pub fn table_enabled() -> bool {
    !env_flag_off("GEC_FLUENCY_TABLE_ENABLED")
}

/// `GEC_FLUENCY_TABLE_ONLY=1/true` = 表独占定案带(灰区/落空走复查路由,
/// 不再调打分网关);缺省 0 = 表只做增量定案,灰区照走网关定案/复查。
pub fn table_only() -> bool {
    std::env::var("GEC_FLUENCY_TABLE_ONLY")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false)
}

/// 打分失败(网络 / 协议 / 空 prompt)
#[derive(Debug, thiserror::Error)]
pub enum FluencyError {
    #[error("fluency request: {0}")]
    Request(#[from] reqwest::Error),
    #[error("fluency response has no prompt logprobs")]
    NoLogprobs,
}

/// 候选排序结论(决策层语义,与 L3 的三态弃权同构)
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum FluencyVerdict {
    /// 候选 i 的 Δ 超边际且领先次优 —— 可定案采纳
    Candidate { index: usize, delta: f64 },
    /// 原文更顺(所有候选都低于 −margin)—— 原文可能本就无错,错误项存疑
    OriginalPreferred { best_delta: f64 },
    /// 灰区:无人超边际 —— 维持原判定或送 LLM 复查
    Abstain,
}

/// 教师强制 fluency 打分器(整句 logP 差分)
#[derive(Debug, Clone)]
pub struct FluencyScorer {
    client: reqwest::Client,
    config: FluencyConfig,
}

impl FluencyScorer {
    pub fn new(config: FluencyConfig) -> Self {
        #[allow(unused_mut)]
        let mut builder = reqwest::Client::builder();
        #[cfg(test)]
        {
            // 仅单测构建:mock 服务在本地回环,不走系统代理(口径同 statistical.rs)
            builder = builder.no_proxy();
        }
        let client = builder.timeout(config.timeout).build().unwrap_or_default();
        Self { client, config }
    }

    /// 从环境变量构建(缺省回落 LLM 主端点)
    pub fn from_env() -> Self {
        Self::new(FluencyConfig::from_env())
    }

    /// 覆盖定案边际(设置面板接入用)
    pub fn with_margin(mut self, margin: f64) -> Self {
        if margin > 0.0 {
            self.config.margin = margin;
        }
        self
    }

    /// ⑤ 打分端点独立配置(生产路径,2026-12-12 核查修复):基线是 LLM 引擎
    /// (设置面)端点;`GEC_FLUENCY_ENDPOINT / MODEL / API_KEY / TIMEOUT_SECS`
    /// 显式设置时覆盖对应字段,未设 / 空白 = 保持引擎配置(文档口径:缺省回落
    /// 主 LLM 端点)。定案边际不在覆盖范围(调用方已用 [`env_margin`] 处理)。
    pub fn with_env_overrides(mut self) -> Self {
        let env_set = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        if let Some(v) = env_set("GEC_FLUENCY_ENDPOINT") {
            self.config.endpoint = v;
        }
        if let Some(v) = env_set("GEC_FLUENCY_MODEL") {
            self.config.model = v;
        }
        if let Some(v) = env_set("GEC_FLUENCY_API_KEY") {
            self.config.api_key = v;
        }
        if let Some(t) = env_set("GEC_FLUENCY_TIMEOUT_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 5)
        {
            self.config.timeout = Duration::from_secs(t);
        }
        self
    }

    /// 教师强制整句 logP(切分无关的总和口径;echo 模式,prompt token 在前)
    async fn logp(&self, text: &str) -> Result<f64, FluencyError> {
        let mut req = self
            .client
            .post(format!(
                "{}/completions",
                self.config.endpoint.trim_end_matches('/')
            ))
            .json(&json!({
                "model": self.config.model,
                "prompt": text,
                "max_tokens": 1,
                "echo": true,
                "logprobs": 3,
                "temperature": 0,
            }));
        if !self.config.api_key.is_empty() {
            req = req.bearer_auth(&self.config.api_key);
        }
        let resp: serde_json::Value = req.send().await?.error_for_status()?.json().await?;
        Self::sum_prompt_logp(&resp).ok_or(FluencyError::NoLogprobs)
    }

    /// 从 completions 响应提取 prompt 区间 logP 总和:
    /// 末尾 1 个是生成 token(echo+max_tokens=1),丢弃;None 值(首 token 等)跳过
    fn sum_prompt_logp(resp: &serde_json::Value) -> Option<f64> {
        let lp = resp["choices"][0]["logprobs"].as_object()?;
        let tokens = lp["tokens"].as_array()?;
        let lps = lp["token_logprobs"].as_array()?;
        if tokens.len() != lps.len() || tokens.is_empty() {
            return None;
        }
        let n = tokens.len() - 1; // 末尾为生成 token
        let mut total = 0.0;
        let mut used = 0;
        for v in &lps[..n] {
            if let Some(l) = v.as_f64() {
                total += l;
                used += 1;
            }
        }
        (used > 0).then_some(total)
    }

    /// 单对差分:Δ = logP(candidate) − logP(original),>0 表示修正更顺
    pub async fn delta(&self, original: &str, candidate: &str) -> Result<f64, FluencyError> {
        let a = self.logp(original).await?;
        let b = self.logp(candidate).await?;
        Ok(b - a)
    }

    /// 候选排序:全部候选低于 −margin → [`FluencyVerdict::OriginalPreferred`];
    /// 有候选 Δ ≥ margin 且领先次优 ≥ margin/2 → [`FluencyVerdict::Candidate`];
    /// 否则 [`FluencyVerdict::Abstain`]。任一候选打分失败按 Abstain 处理
    /// (打分是增量信号,失败不推翻既有判定)
    pub async fn rank(
        &self,
        original: &str,
        candidates: &[&str],
    ) -> Result<FluencyVerdict, FluencyError> {
        if candidates.is_empty() {
            return Ok(FluencyVerdict::Abstain);
        }
        let mut deltas = Vec::with_capacity(candidates.len());
        for c in candidates {
            match self.delta(original, c).await {
                Ok(d) => deltas.push(d),
                Err(_) => return Ok(FluencyVerdict::Abstain),
            }
        }
        let m = self.config.margin;
        let (best_i, &best) = deltas
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .expect("non-empty");
        if best >= m {
            // 领先次优不足半个边际视为多候选歧义,不定案
            let runner_up = deltas
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != best_i)
                .map(|(_, d)| *d)
                .fold(f64::NEG_INFINITY, f64::max);
            if best - runner_up >= m / 2.0 {
                return Ok(FluencyVerdict::Candidate {
                    index: best_i,
                    delta: best,
                });
            }
            return Ok(FluencyVerdict::Abstain);
        }
        if best <= -m {
            return Ok(FluencyVerdict::OriginalPreferred { best_delta: best });
        }
        Ok(FluencyVerdict::Abstain)
    }
}

/// 蒸馏标量表(编辑实例上下文,LFTAB01 二进制;格式与查表口径见
/// `tools/distill-fluency/README.md` 与 `common.py`,口径零重造):
/// - 键 = blake2b-8 过 `w\0左 w 字\0op\0原片段\0修正片段\0右 w 字`,
///   w ∈ {3,2,1,0}(查表深→浅回退;w=0 是无上下文的「字对规则」层);
///   偏移安全换算与 `common.span_char_bounds` 同口径(截断字节按字符丢弃);
///   op 的 S→R 归一;
/// - 值 = 教师 Δ 均值;句对 Δ̂ = Σ 编辑 Δ̂ᵢ;词组级替换全部落空时 difflib 式
///   字级对齐后逐子编辑递归查表求和(同 `common.char_diffs` / `predict`);
/// - 编辑全部落空 → 该编辑贡献 0(未知不定案)。
pub mod table {
    use blake2::{Blake2b, Digest};
    use digest::typenum::U8;
    use std::collections::HashMap;

    /// 上下文窗口最大深度(与 `common.MAX_DEPTH` 对齐)
    pub const MAX_DEPTH: usize = 3;

    /// LFTAB01 二进制表:v1,magic 8B `"LFTAB01\0"` | u32 n_entries | u32 max_depth |
    /// n × { u64 key(LE) | f32 mean_delta(LE) | u32 count(LE) } 按 key 升序。
    /// 读侧只取 key → mean(count 供建表侧加权/淘汰,消费不参与)
    #[derive(Debug, Clone)]
    pub struct TableScorer {
        entries: HashMap<u64, f32>,
    }

    impl TableScorer {
        /// 读 LFTAB01 表;magic 不对 / 尾部未对齐(表损坏)→ [`None`]
        pub fn load(path: &std::path::Path) -> Option<Self> {
            let blob = std::fs::read(path).ok()?;
            if blob.len() < 16 || &blob[..8] != b"LFTAB01\0" {
                return None;
            }
            let n = u32::from_le_bytes(blob[8..12].try_into().ok()?) as usize;
            let mut entries = HashMap::with_capacity(n.min(1 << 21));
            let mut off = 16usize;
            for _ in 0..n {
                if off + 16 > blob.len() {
                    return None;
                }
                let key = u64::from_le_bytes(blob[off..off + 8].try_into().unwrap());
                let mean = f32::from_le_bytes(blob[off + 8..off + 12].try_into().unwrap());
                entries.insert(key, mean);
                off += 16; // + 4 字节 count(读侧不用)
            }
            if off != blob.len() {
                return None; // 尾部未对齐 = 表损坏(与 common.read_table 同口径)
            }
            Some(Self { entries })
        }

        pub fn len(&self) -> usize {
            self.entries.len()
        }

        pub fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }

        /// 全局查表(建表侧/单测用)
        pub fn lookup(&self, key: u64) -> Option<f32> {
            self.entries.get(&key).copied()
        }

        /// 单编辑查表:`src` 原句(utf-8 字节)、`span` 句内字节偏移、
        /// op 原始值("S" 归一为 "R")、`src_text`/`ref_text` 为片段文本。
        /// 深度 3→0 回退;词组级替换全部落空 → 字级分解后逐子编辑递归查表
        /// 求和(同 `common.predict`);全部落空 → [`None`](未知不定案)。
        /// `span` 处片段对不上 `src_text` → [`None`]
        pub fn predict_edit(
            &self,
            src: &[u8],
            span: (usize, usize),
            op_raw: &str,
            src_text: &str,
            ref_text: &str,
        ) -> Option<f64> {
            let a = span.0.min(src.len());
            let b = span.1.clamp(a, src.len());
            if std::str::from_utf8(&src[a..b]).ok() != Some(src_text) {
                return None; // 偏移口径对不上(src 校验失败)
            }
            for key in edit_keys(src, a, b, op_raw, src_text, ref_text) {
                if let Some(&mean) = self.entries.get(&key) {
                    return Some(mean as f64);
                }
            }
            // 词组级分解兜底:字级对齐退化为原编辑(不等长整体 / 单子同文)时
            // 与直接命中同构,不重复查同一键(同 common.predict 条件)
            let subs = char_diffs(src_text, ref_text);
            let degenerate = subs.is_empty()
                || (subs.len() == 1 && subs[0].src == src_text && subs[0].ref_txt == ref_text);
            if degenerate {
                return None;
            }
            // 子编辑在句内的字节 span:编辑起点字符偏移 + 子编辑字符偏移
            let base = char_index(src, a);
            let mut total = 0.0;
            for s in subs {
                let cs = base + s.src_pos;
                let sb = byte_index(src, cs);
                let eb = byte_index(src, cs + s.src.chars().count());
                if let Some(d) = self.predict_edit(src, (sb, eb), "R", &s.src, &s.ref_txt) {
                    total += d;
                }
            }
            Some(total)
        }
    }

    /// 编辑的 w=MAX_DEPTH..0 键(查表深→浅回退);canonical 以 \0 分隔
    /// (同 `common.edit_keys`:blake2b digest_size=8,取 LE u64)
    fn edit_keys<'a>(
        src: &'a [u8],
        a: usize,
        b: usize,
        op_raw: &'a str,
        src_text: &'a str,
        ref_text: &'a str,
    ) -> impl Iterator<Item = u64> + 'a {
        let op = if op_raw == "S" { "R" } else { op_raw }; // cscd 的 S 表替换 → R 统一口径
        let ca = char_index(src, a);
        let cb = char_index(src, b);
        (0..=MAX_DEPTH).map(move |w| {
            let left = byte_range(src, ca.saturating_sub(w), ca);
            let right = byte_range(src, cb, cb + w);
            let mut canonical = String::with_capacity(
                left.len() + right.len() + src_text.len() + ref_text.len() + 32,
            );
            canonical.push_str(&w.to_string());
            canonical.push('\0');
            canonical.push_str(&String::from_utf8_lossy(left));
            canonical.push('\0');
            canonical.push_str(op);
            canonical.push('\0');
            canonical.push_str(src_text);
            canonical.push('\0');
            canonical.push_str(ref_text);
            canonical.push('\0');
            canonical.push_str(&String::from_utf8_lossy(right));
            let digest = Blake2b::<U8>::digest(canonical.as_bytes());
            u64::from_le_bytes(digest[..8].try_into().expect("8 字节摘要"))
        })
    }

    /// 字节偏移 → 字符下标(不越界;截断在码点中间时按 `common.span_char_bounds`
    /// 的 utf-8 ignore 口径丢弃残字节)
    fn char_index(data: &[u8], byte_pos: usize) -> usize {
        let end = byte_pos.min(data.len());
        let head = &data[..end];
        // 完整字符数:统计非续字节(0b10xxxxxx 之外的字节)
        head.iter().filter(|&&b| b & 0xC0 != 0x80).count()
    }

    /// 字符下标 → 字节偏移(下标 ≥ 字符数时取尾)
    fn byte_index(data: &[u8], char_pos: usize) -> usize {
        if char_pos == 0 {
            return 0;
        }
        let mut n = 0usize;
        for (i, &b) in data.iter().enumerate() {
            if b & 0xC0 != 0x80 {
                n += 1;
                // n 是 1-based 计数;char_pos 0-based → 第 char_pos+1 个非续字节
                if n == char_pos + 1 {
                    return i;
                }
            }
        }
        data.len()
    }

    /// 字符下标区间 → 字节区间(右端截断安全)
    fn byte_range(data: &[u8], c0: usize, c1: usize) -> &[u8] {
        let s = byte_index(data, c0);
        let e = byte_index(data, c1).max(s);
        &data[s..e]
    }

    /// 字级编辑分解(对外封装;同 `common.char_diffs` 口径)。
    /// 返回 (原片段文本, 修正片段文本, 在 src_text 内的字符偏移)
    pub fn char_diffs_public(a: &str, b: &str) -> Vec<(String, String, usize)> {
        char_diffs(a, b)
            .into_iter()
            .map(|s| (s.src, s.ref_txt, s.src_pos))
            .collect()
    }

    /// 字级编辑分解项(子编辑在 `src_text` 内的**字符**偏移)
    pub struct SubEdit {
        pub src_pos: usize,
        pub src: String,
        pub ref_txt: String,
    }

    /// 词组级替换 → 字级编辑序列(difflib SequenceMatcher 的 Rust 等价实现;
    /// 等长 1 字 replace 拆单字替换可命中字级表,其余保留整体编辑递归查表——
    /// 同 `common.char_diffs` 的口径,autojunk 关闭)
    fn char_diffs(a: &str, b: &str) -> Vec<SubEdit> {
        if a == b {
            return Vec::new();
        }
        let ac: Vec<char> = a.chars().collect();
        let bc: Vec<char> = b.chars().collect();
        let ops = sequence_opcodes(&ac, &bc);
        let mut out = Vec::new();
        let mut pos = 0usize; // ac 内字符下标
        for (tag, i1, i2, j1, j2) in ops {
            match tag {
                Op::Equal => pos += i2 - i1,
                Op::Replace if i2 - i1 == 1 && j2 - j1 == 1 => {
                    out.push(SubEdit {
                        src_pos: pos,
                        src: String::from(ac[i1]),
                        ref_txt: String::from(bc[j1]),
                    });
                    pos += 1;
                }
                Op::Delete => {
                    out.push(SubEdit {
                        src_pos: pos,
                        src: ac[i1..i2].iter().collect(),
                        ref_txt: String::new(),
                    });
                    pos += i2 - i1;
                }
                Op::Insert => {
                    out.push(SubEdit {
                        src_pos: pos,
                        src: String::new(),
                        ref_txt: bc[j1..j2].iter().collect(),
                    });
                }
                // 不等长 replace / 其余:整体单子编辑(字级对齐不可靠)
                _ => {
                    out.push(SubEdit {
                        src_pos: pos,
                        src: ac[i1..i2].iter().collect(),
                        ref_txt: bc[j1..j2].iter().collect(),
                    });
                    pos += i2 - i1;
                }
            }
        }
        out
    }

    /// difflib 对齐块类型(归类后的 opcode)
    #[derive(Debug, PartialEq, Clone, Copy)]
    enum Op {
        Equal,
        Replace,
        Delete,
        Insert,
    }

    fn sequence_opcodes(ac: &[char], bc: &[char]) -> Vec<(Op, usize, usize, usize, usize)> {
        let blocks = matching_blocks(ac, bc);
        // 归一:块间 gap 归类为 Replace / Delete / Insert / Equal
        let mut ops = Vec::new();
        let mut ai = 0usize;
        let mut bj = 0usize;
        for (i, j, n) in blocks.into_iter().chain(vec![(ac.len(), bc.len(), 0)]) {
            let (di, dj) = (i - ai, j - bj);
            if di > 0 && dj > 0 {
                ops.push((Op::Replace, ai, i, bj, j));
            } else if di > 0 {
                ops.push((Op::Delete, ai, i, bj, bj));
            } else if dj > 0 {
                ops.push((Op::Insert, ai, ai, bj, j));
            }
            if n > 0 {
                ops.push((Op::Equal, i, i + n, j, j + n));
            }
            ai = i + n;
            bj = j + n;
        }
        ops
    }

    /// 字符下标 → 字节偏移(下标 ≥ 字符数时取尾)
    pub fn byte_index_pub(data: &[u8], char_pos: usize) -> usize {
        byte_index(data, char_pos)
    }

    /// 字节偏移 → 字符下标(对外封装)
    pub fn char_index_pub(data: &[u8], byte_pos: usize) -> usize {
        char_index(data, byte_pos)
    }

    /// difflib `get_matching_blocks`:递归找最长匹配块(首块优先),
    /// 末尾合成哨兵块 (len_a, len_b, 0)。`find_longest_match` 的
    /// 平局规则:j2 固定时按 i 递增取先;同长取先见者(与 Python 的
    /// 遍历序一致——Python 是 a 索引外层循环)
    fn matching_blocks(ac: &[char], bc: &[char]) -> Vec<(usize, usize, usize)> {
        // b2j 索引(与 difflib 相同,autojunk 关闭时不过滤)
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (j, &c) in bc.iter().enumerate() {
            b2j.entry(c).or_default().push(j);
        }
        let mut out = Vec::new();
        let mut queue: Vec<(usize, usize, usize, usize)> = vec![(0, ac.len(), 0, bc.len())];
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            if alo >= ahi || blo >= bhi {
                continue;
            }
            // 递归式展开(Python 队列序:先左后右;栈式展开先右后左 →
            // 后段先处理,与 Python 的遍历序等价——最终排序一致)
            let Some((i, j, k)) = find_longest_match(ac, bc, alo, ahi, blo, bhi, &b2j) else {
                continue;
            };
            if k > 0 {
                out.push((i, j, k));
            }
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
        out.sort();
        out.push((ac.len(), bc.len(), 0));
        out
    }

    fn find_longest_match(
        ac: &[char],
        _bc: &[char],
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
        b2j: &HashMap<char, Vec<usize>>,
    ) -> Option<(usize, usize, usize)> {
        let mut besti = alo;
        let mut bestj = blo;
        let mut bestsize = 0usize;
        // 注意:b2j 列的是 b 的**全局**下标;窗口内相对位置必须自行
        // 钳到 [blo, bhi),否则 j - blo 在无交集时下溢(difflib 的
        // j2len 窗口口径)
        let mut j2len: Vec<usize> = vec![0; bhi.saturating_sub(blo + 1)];
        for (i, &ci) in ac[alo..ahi].iter().enumerate() {
            let i = alo + i;
            let mut newj2len = vec![0usize; j2len.len()];
            if let Some(js) = b2j.get(&ci) {
                for &j in js {
                    if (blo..bhi).contains(&j) {
                        let rel = j - blo;
                        let k = if rel > 0 { j2len[rel - 1] } else { 0 } + 1;
                        if rel < newj2len.len() {
                            newj2len[rel] = k;
                        }
                        if k > bestsize {
                            // 防御:k 是 ac[i]/bc[j] 起的最长匹配长度,
                            // 理论 k ≤ min(ahi-i, bhi-j);下溢即口径 bug
                            besti = i.saturating_sub(k - 1);
                            bestj = j.saturating_sub(k - 1);
                            bestsize = k;
                        }
                    }
                }
            }
            j2len = newj2len;
        }
        (bestsize > 0).then_some((besti, bestj, bestsize))
    }
}

/// 复核报告(阶段事件 / 日志用)
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct FluencyReviewReport {
    /// 实际打分数(去重后)
    pub scored: usize,
    /// 因「原文更顺」被剔错的错误数
    pub dropped: usize,
    /// 打分失败按保留处理的数
    pub failed: usize,
    /// ⑤ 定案数(最优候选 Δ ≥ margin,纯查分即可采纳,无需 LLM 复查)
    pub settled: usize,
    /// 灰区数(0 < Δ ≤ margin → ⑤ 复查路由送 LLM 定向复查)
    pub gray: usize,
    /// 多候选按 fluency 重排的错误数(fluency 独占排序位)
    pub ranked: usize,
    /// 蒸馏表纯查分定案数(表命中且 |Δ̂| ≥ margin,不再调 35B 网关)
    #[serde(default, skip_serializing_if = "is_zero")]
    pub table_settled: usize,
    /// 表判不了(编辑全部落空)数 → 回落网关 / 复查路由
    #[serde(default, skip_serializing_if = "is_zero")]
    pub table_missed: usize,
    /// 灰区错误的原文 span(字节偏移;送定向 LLM 复查前由调用方合并去重)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gray_spans: Vec<[usize; 2]>,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

/// ⑤ 流畅性复核 + 排序(生产默认通道;A/B 定案见 `tools/rerank-vs-fluency/RESULTS.md`):
/// 对带修正 / 带多候选的错误逐个验分——
/// - Δ ≤ −margin →「原文更顺」剔错;
/// - 最优候选 Δ ≥ margin → 定案(纯查分采纳,无需 LLM 复查);
/// - 0 < Δ ≤ margin → 灰区,span 记入报告(调用方 ⑤ 复查路由送 LLM 定向复查);
/// - 多候选(`suggestions` ≥ 2 且打分成功 ≥ 2)→ 按 fluency Δ 降序**重排**
///   候选(fluency 独占排序位),`correction` 同步为最优候选。
///
/// 打分对 = 错误所在**句**的原文 vs 把 span 替换为候选后的句子
///(句级打分即试验 A 验证过的口径;span 不在任何句内时退化为
/// `original` vs 候选 短文本对)。(原文, 候选文) 相同的对共享一次打分。
/// 打分失败 / 无 logprobs 一律保留(增量信号不推翻既有判定)。
pub async fn review_errors(
    scorer: &FluencyScorer,
    text: &str,
    errors: &mut Vec<shared_model::Error>,
) -> FluencyReviewReport {
    review_errors_with_table(scorer, text, errors, None).await
}

/// 同 [`review_errors`],另可挂蒸馏标量表([`table::TableScorer`],2026-12-12 接入):
///
/// - 表命中且 |Δ̂| ≥ margin 的定案带纯查分定案/剔错,不再调 35B 网关;
/// - 表判不了(编辑全落空)/ 灰区 → 照常走网关打分与 ⑤ 复查路由(路由不拆);
/// - 挂表时多候选重排也以 Δ̂ 为准(表判得了的候选不再送网关)。
///
/// `GEC_FLUENCY_TABLE_ONLY=1` 时表命中带不再回网关定案,灰区/落空送复查路由。
pub async fn review_errors_with_table(
    scorer: &FluencyScorer,
    text: &str,
    errors: &mut Vec<shared_model::Error>,
    tbl: Option<&table::TableScorer>,
) -> FluencyReviewReport {
    use std::collections::HashMap;
    let mut report = FluencyReviewReport::default();
    let table_only = tbl.is_some() && crate::fluency::table_only();
    let sentences = crate::knowledge_recall::split_sentences(text);
    // 句表:包含 span 起点的句(字节偏移语义一致)
    let containing = |start: usize| {
        sentences
            .iter()
            .find(|(_, s, e)| *s <= start && start < *e)
            .map(|(s, s0, e0)| (s.clone(), *s0, *e0))
    };
    // 候选的句级打分对(span 吸附 char 边界;吸附后退化为同点 → 无法句级打分)
    let sentence_pair = |err: &shared_model::Error, candidate: &str| -> Option<(String, String)> {
        match containing(err.span[0]) {
            Some((sentence, s0, _)) => {
                let snap_floor = |i: usize| {
                    let mut i = i.min(sentence.len());
                    while i > 0 && !sentence.is_char_boundary(i) {
                        i -= 1;
                    }
                    i
                };
                let rel = snap_floor(err.span[0].saturating_sub(s0));
                let rel_end = snap_floor((err.span[1].saturating_sub(s0)).min(sentence.len()));
                if rel_end <= rel {
                    return None;
                }
                let mut fixed_sentence = String::with_capacity(sentence.len());
                fixed_sentence.push_str(&sentence[..rel]);
                fixed_sentence.push_str(candidate);
                fixed_sentence.push_str(&sentence[rel_end..]);
                Some((sentence, fixed_sentence))
            }
            None => Some((err.original.clone(), candidate.to_string())),
        }
    };
    // 表侧句坐标表(与 sentence_pair 同一 containing 口径;查表键的上下文
    // 取自原句字节,同建表侧金集的句内偏移)
    let sentence_table = sentences.clone();
    let margin = scorer.config.margin;
    let mut cache: HashMap<(String, String), f64> = HashMap::new();
    let mut drop_mask = vec![false; errors.len()];
    for (i, err) in errors.iter_mut().enumerate() {
        // 候选表 = correction(即 suggestions[0])+ suggestions 去重、剔与原文全等
        // (持有 String 所有权:后续重排会变更 err,引用会被借折)
        let mut cands: Vec<String> = Vec::new();
        if let Some(c) = err.correction.as_deref()
            && c != err.original
            && !cands.iter().any(|t| t == c)
        {
            cands.push(c.to_string());
        }
        for s in &err.suggestions {
            let t = s.text.as_str();
            if !t.is_empty() && t != err.original && !cands.iter().any(|u| u == t) {
                cands.push(t.to_string());
            }
        }
        if cands.is_empty() {
            continue;
        }
        // ① 表侧查分(2026-12-12 蒸馏表接入):逐候选把 span 替换为候选后逐
        // 编辑查表(深度 3→0 回退,口径 = common.predict);编辑全落空 → 该候选
        // 表判不了(None)——逐编辑查分与句对 Δ̂ 同构(编辑间交互忽略,
        // 与建表假设一致;验证数字见 tools/distill-fluency/REPORT.md)。
        // 表命中的定案带/剔错带纯查分定案(不再调 35B 网关);
        // 表判得了但未定案(灰区)/ 表判不了的 → 回落网关打分(路由不拆)。
        // 多候选混合:表判得了的候选免网关,落空的照走网关,两侧合并取最优
        let mut table_delta: Vec<(usize, f64)> = Vec::with_capacity(cands.len());
        if let Some(t) = tbl {
            for (ci, c) in cands.iter().enumerate() {
                match table_edit_delta(t, err, &sentence_table, c) {
                    Some(d) => {
                        table_delta.push((ci, d));
                    }
                    None => {
                        report.table_missed += 1;
                    }
                }
            }
        }
        // ② 网关侧打分(无表 / 表判不了 / 灰区):去重缓存;全部失败 → 保留不推翻。
        // table_only 形态:表判得了的候选不再调网关(灰区/落空才走);
        // 缺省形态:表判得了但未定案(灰区)的候选照旧网关定案/复查
        let mut scored: Vec<(usize, f64)> = Vec::with_capacity(cands.len()); // (候选下标, Δ)
        for (ci, c) in cands.iter().enumerate() {
            if table_only && table_delta.iter().any(|(c2, _)| c2 == &ci) {
                continue;
            }
            let Some((orig, fixed)) = sentence_pair(err, c) else {
                continue;
            };
            let key = (orig.clone(), fixed.clone());
            let delta = match cache.get(&key) {
                Some(d) => *d,
                None => match scorer.delta(&orig, &fixed).await {
                    Ok(d) => {
                        report.scored += 1;
                        d
                    }
                    Err(_) => {
                        report.failed += 1;
                        continue;
                    }
                },
            };
            cache.insert(key, delta);
            scored.push((ci, delta));
        }
        // ③ 表判 + 网关判合并(混合形态:表未命中的候选走网关;缺省形态下
        // 表判得了的灰区候选也在 scored 里):排序/定案/剔错在合并表上取最优
        let mut merged: Vec<(usize, f64)> = table_delta.clone();
        merged.extend(scored.iter().copied());
        scored = merged;
        if scored.is_empty() {
            continue;
        }
        // 排序位(fluency 独占):多候选打分成功 ≥ 2 → suggestions 按 Δ 降序重排,
        // correction 同步为最优候选;未打分的候选视为最差(Δ = −∞)沉底
        if scored.len() >= 2 && err.suggestions.len() >= 2 {
            let delta_of = |s: &shared_model::Suggestion| -> f64 {
                scored
                    .iter()
                    .find(|(ci, _)| cands.get(*ci).is_some_and(|u| u == &s.text))
                    .map(|(_, d)| *d)
                    .unwrap_or(f64::NEG_INFINITY)
            };
            err.suggestions.sort_by(|a, b| {
                delta_of(b)
                    .partial_cmp(&delta_of(a))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if let Some(best) = err.suggestions.first() {
                err.correction = Some(best.text.clone());
            }
            report.ranked += 1;
        }
        let &(bi, bd) = scored
            .iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .expect("non-empty");
        // 定案带归因:Δ̂ 来自表 → 纯查分定案计数(不再调网关);来自网关 → settled
        let from_table = table_delta
            .iter()
            .any(|(ci, d)| *ci == bi && (*d - bd).abs() < 1e-9);
        if bd <= -margin {
            drop_mask[i] = true;
            report.dropped += 1;
            tracing::info!(
                error_type = %err.error_type,
                source = err.source.as_deref().unwrap_or("?"),
                original = %err.original,
                correction = %cands[bi],
                delta = bd,
                "⑤ 流畅性复核:原文更顺,剔错(候选存疑)"
            );
        } else if bd >= margin {
            if from_table {
                report.table_settled += 1;
            } else {
                report.settled += 1;
            }
        } else {
            // 灰区 → ⑤ 复查路由(调用方在 ③ LLM 未跑时送定向复查)
            report.gray += 1;
            report.gray_spans.push(err.span);
        }
    }
    if report.dropped > 0 {
        let mut kept = Vec::with_capacity(errors.len() - report.dropped);
        for (i, err) in std::mem::take(errors).into_iter().enumerate() {
            if !drop_mask[i] {
                kept.push(err);
            }
        }
        *errors = kept;
    }
    report
}

/// 单错误单候选的表侧查分:span 吸附到所在句的字符边界(与 `sentence_pair`
/// 同一口径),把 `[rel, rel_end)` 的原文片段替换为候选 → 字级 difflib 分解
/// 拆子编辑 → 每子编辑在**原句字节**上查表(深度 3→0 回退;键上下文取原句
/// 字节,同建表侧 collect 的句内偏移)。全部编辑落空 → None(表判不了);
/// 部分落空时落空编辑贡献 0(同 `common.predict` 的句对求和口径)。
/// 不在任何句内的 span 退化为原文短文本对(同 `sentence_pair` 的退化形态)。
fn table_edit_delta(
    t: &table::TableScorer,
    err: &shared_model::Error,
    sentences: &[(String, usize, usize)],
    candidate: &str,
) -> Option<f64> {
    // 定位打分句:span 起点所在句;吸附后同点 → 无法句级定位,退化短文本对
    let (src_bytes, rel, rel_end): (&[u8], usize, usize) = match sentences
        .iter()
        .find(|(_, s, e)| *s <= err.span[0] && err.span[0] < *e)
    {
        Some((sentence, s0, _)) => {
            let snap_floor = |i: usize| {
                let mut i = i.min(sentence.len());
                while i > 0 && !sentence.is_char_boundary(i) {
                    i -= 1;
                }
                i
            };
            let rel = snap_floor(err.span[0].saturating_sub(*s0));
            let rel_end = snap_floor((err.span[1].saturating_sub(*s0)).min(sentence.len()));
            if rel_end <= rel {
                (err.original.as_bytes(), 0, 0)
            } else {
                // 句内相对字符偏移(表键上下文以句首为原点;与建表侧一致)
                (sentence.as_bytes(), rel, rel_end)
            }
        }
        None => (err.original.as_bytes(), 0, 0),
    };
    // rel/rel_end 是句内**字节**偏移(同 sentence_pair 的切片口径);
    // 子编辑的 char 偏移以 src_text 起点为原点 → 先换算成句内字符下标
    let src_text = std::str::from_utf8(&src_bytes[rel..rel_end]).ok()?;
    // 字级分解(orig 片段 → candidate):拆子编辑逐个查表
    let subs = table::char_diffs_public(src_text, candidate);
    if subs.is_empty() {
        return Some(0.0); // 候选与原文片段全等(理论不可达,防御)
    }
    let base_char = table::char_index_pub(src_bytes, rel);
    let mut total = 0.0;
    let mut hit_any = false;
    for (s_src, s_ref, cs) in subs {
        let sb = table::byte_index_pub(src_bytes, base_char + cs);
        let eb = table::byte_index_pub(src_bytes, base_char + cs + s_src.chars().count());
        // 子编辑一律替换口径(S/R 归一后同键);insert 的 ref 走插入键、
        // delete 的 ref 为空串——edit_keys 的 op 参数原样进键
        let op = if s_src.is_empty() { "I" } else { "R" };
        if let Some(d) = t.predict_edit(src_bytes, (sb, eb), op, &s_src, &s_ref) {
            total += d;
            hit_any = true;
        }
    }
    if hit_any { Some(total) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;
    use std::sync::Mutex;

    /// 本地 mock completions 服务:每 prompt token 返回固定 logprob,并追加 1 个
    /// 生成 token(验证其被丢弃)。Authorization 头经中间件捕获到 `auth_seen`。
    async fn mock_scorer(
        per_tok_lp: f64,
        seen: std::sync::Arc<Mutex<Vec<usize>>>,
        auth_seen: std::sync::Arc<Mutex<Vec<String>>>,
    ) -> String {
        let app = axum::Router::new()
            .route(
                "/v1/completions",
                axum::routing::post(move |body: axum::body::Bytes| async move {
                    let rb: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    let prompt = rb["prompt"].as_str().unwrap_or("").to_string();
                    seen.lock().unwrap().push(prompt.chars().count());
                    // 每字 1 个 prompt token,固定 logprob;末尾 1 个生成 token 给 −99(应被丢弃)
                    let n = prompt.chars().count();
                    let tokens: Vec<String> = (0..n)
                        .map(|i| format!("t{i}"))
                        .chain(["GEN".into()])
                        .collect();
                    let mut lps: Vec<f64> = vec![per_tok_lp; n];
                    lps.push(-99.0);
                    lps[0] = 0.0; // 首 token 常为 None 的替身:给 0 不影响求和口径验证
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "choices": [{ "logprobs": { "tokens": tokens, "token_logprobs": lps } }]
                        })),
                    )
                        .into_response()
                }),
            )
            .layer(axum::middleware::from_fn(
                move |req: axum::extract::Request<axum::body::Body>,
                      next: axum::middleware::Next| {
                    let auth_seen = auth_seen.clone();
                    async move {
                        let auth = req
                            .headers()
                            .get("authorization")
                            .map(|v| v.to_str().unwrap_or("").to_string())
                            .unwrap_or_default();
                        auth_seen.lock().unwrap().push(auth);
                        next.run(req).await
                    }
                },
            ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        format!("http://{addr}/v1")
    }

    fn scorer_config(endpoint: String) -> FluencyConfig {
        FluencyConfig {
            endpoint,
            model: "mock".into(),
            api_key: "sk-test".into(),
            timeout: Duration::from_secs(5),
            margin: 1.0,
        }
    }

    #[tokio::test]
    async fn delta_uses_sum_drops_generated_token() {
        let seen: std::sync::Arc<Mutex<Vec<usize>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
        let auth_seen: std::sync::Arc<Mutex<Vec<String>>> =
            std::sync::Arc::new(Mutex::new(Vec::new()));
        let endpoint = mock_scorer(-1.5, seen.clone(), auth_seen.clone()).await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        // 原文 4 字:logP = -1.5 × 4;修正 6 字:logP = -1.5 × 6
        let d = scorer.delta("abcd", "abcdef").await.unwrap();
        assert!(
            (d - (-3.0)).abs() < 1e-9,
            "Δ = {d},应为 -3.0(切分无关的总和口径)"
        );
        assert_eq!(seen.lock().unwrap().len(), 2);
        let auths = auth_seen.lock().unwrap();
        assert_eq!(auths.len(), 2);
        assert_eq!(auths[0], "Bearer sk-test", "API key 应透传");
    }

    #[tokio::test]
    async fn rank_picks_candidate_above_margin() {
        let e1 = mock_scorer(
            -0.5,
            std::sync::Arc::new(Mutex::new(Vec::new())),
            std::sync::Arc::new(Mutex::new(Vec::new())),
        )
        .await;
        let mut cfg = scorer_config(e1);
        cfg.margin = 1.0;
        // 同一端点上原文与两个候选无法区分 → 用手工 delta 序列验证判定逻辑
        let scorer = FluencyScorer::new(cfg);
        // 端点固定每 token 分:rank 的判定逻辑单独测(见下)
        let _ = scorer;
        // 判定逻辑单测:
        assert_eq!(
            verdict_for(&[2.0, 0.1], 1.0),
            FluencyVerdict::Candidate {
                index: 0,
                delta: 2.0
            }
        );
        assert_eq!(verdict_for(&[2.0, 1.8], 1.0), FluencyVerdict::Abstain); // 领先不足半边际
        assert_eq!(
            verdict_for(&[-2.0, -1.5], 1.0),
            FluencyVerdict::OriginalPreferred { best_delta: -1.5 }
        );
        assert_eq!(verdict_for(&[0.2, -0.1], 1.0), FluencyVerdict::Abstain);
    }

    /// 把 rank 的判定段抽成纯函数验证(与 rank 内逻辑同构)
    fn verdict_for(deltas: &[f64], m: f64) -> FluencyVerdict {
        let (best_i, &best) = deltas
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        if best >= m {
            let runner = deltas
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != best_i)
                .map(|(_, d)| *d)
                .fold(f64::NEG_INFINITY, f64::max);
            return if best - runner >= m / 2.0 {
                FluencyVerdict::Candidate {
                    index: best_i,
                    delta: best,
                }
            } else {
                FluencyVerdict::Abstain
            };
        }
        if best <= -m {
            return FluencyVerdict::OriginalPreferred { best_delta: best };
        }
        FluencyVerdict::Abstain
    }

    #[tokio::test]
    async fn missing_logprobs_is_error() {
        let app = axum::Router::new().route(
            "/v1/completions",
            axum::routing::post(|| async move {
                axum::Json(serde_json::json!({"choices": [{"logprobs": null}]})).into_response()
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        let scorer = FluencyScorer::new(scorer_config(format!("http://{addr}/v1")));
        assert!(matches!(
            scorer.delta("a", "b").await,
            Err(FluencyError::NoLogprobs)
        ));
    }

    #[tokio::test]
    async fn review_errors_drops_original_preferred() {
        // 每 token logprob = -1.0:2 字换 6 字 → 修正句多 4 token → Δ=-4 ≤ -margin 剔错;
        // 等长替换 → Δ=0 → 灰区保留(负 logprob 下修正句越短 Δ 越正——剔错方向是「变差」)
        let endpoint = mock_scorer(
            -1.0,
            std::sync::Arc::new(Mutex::new(Vec::new())),
            std::sync::Arc::new(Mutex::new(Vec::new())),
        )
        .await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        let text = "abcdef ghij.";
        let mut errors = vec![
            // 2 字换 6 字 → 句多 4 token → Δ=-4 剔错
            shared_model::Error::new(
                "zh",
                "spelling",
                0.9,
                [0, 2],
                "ab",
                Some("xxxxxx".into()),
                "加长修正",
            ),
            // 等长替换 → Δ=0 → 灰区保留
            shared_model::Error::new(
                "zh",
                "spelling",
                0.9,
                [8, 9],
                "i",
                Some("k".into()),
                "替换修正",
            ),
            // 无修正 → 不参与复核
            shared_model::Error::new("zh", "grammar", 0.9, [4, 5], "e", None, "无修正"),
        ];
        let report = review_errors(&scorer, text, &mut errors).await;
        assert_eq!(report.dropped, 1);
        // 等长替换 → Δ=0 → 灰区(⑤ 复查路由候选)
        assert_eq!(report.gray, 1);
        assert_eq!(report.gray_spans, vec![[8, 9]]);
        // 带修正且被复核的错误只剩等长替换那条;无修正的原样保留
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].original, "i");
        assert_eq!(errors[1].correction, None);
    }

    #[tokio::test]
    async fn review_errors_ranks_suggestions_by_fluency() {
        // 每 token logprob = -1.0:suggestion A 把 2 字换 4 字 → 句 +2 token → Δ=-2;
        // suggestion B 等长替换 → Δ=0。margin 1.0:无人超 +1.0 / 无人 ≤ -1.0 → 灰区,
        // 但多候选应被重排:B(Δ=0) 升首,correction 同步为 B(不剔错)
        let endpoint = mock_scorer(
            -1.0,
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        )
        .await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        let text = "abcdef ghij.";
        let mut errors = vec![shared_model::Error::new(
            "zh",
            "spelling",
            0.9,
            [0, 2],
            "ab",
            Some("cdef".into()),
            "加长候选(A,应沉底)",
        )];
        // 追加两个候选(与 correction 同文的首建议 + 等长替换 Δ=0 更顺者):
        // 候选表去重后 ["cdef"(correction/suggestions[0]), "cd"]
        errors[0]
            .suggestions
            .push(shared_model::Suggestion::new("cdef", 0.7));
        errors[0]
            .suggestions
            .push(shared_model::Suggestion::new("cd", 0.5));
        let report = review_errors(&scorer, text, &mut errors).await;
        assert_eq!(report.dropped, 0);
        assert_eq!(report.ranked, 1, "两候选均打分成功应计入重排");
        assert_eq!(report.gray, 1);
        // 重排后:更顺的 "cd" 升首,correction 同步;A 沉底
        assert_eq!(errors[0].suggestions[0].text, "cd");
        assert_eq!(errors[0].correction.as_deref(), Some("cd"));
    }

    #[tokio::test]
    async fn review_errors_keeps_on_scorer_failure() {
        // 端点回 null logprobs → 全部打分失败但错误全保留(增量信号不推翻判定)
        let app = axum::Router::new().route(
            "/v1/completions",
            axum::routing::post(|| async move {
                axum::Json(serde_json::json!({"choices": [{"logprobs": null}]})).into_response()
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        let scorer = FluencyScorer::new(scorer_config(format!("http://{addr}/v1")));
        let mut errors = vec![shared_model::Error::new(
            "zh",
            "spelling",
            0.9,
            [0, 2],
            "ab",
            Some("cd".into()),
            "替换修正",
        )];
        let report = review_errors(&scorer, "abcdef", &mut errors).await;
        assert_eq!(report.failed, 1);
        assert_eq!(report.dropped, 0);
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn env_overrides_prefer_fluency_vars() {
        // 生产路径覆盖:显式设置覆盖引擎基线,未设字段保持基线
        unsafe {
            std::env::set_var("GEC_FLUENCY_MODEL", "f-model");
            std::env::set_var("GEC_FLUENCY_TIMEOUT_SECS", "90");
            std::env::remove_var("GEC_FLUENCY_ENDPOINT");
            std::env::remove_var("GEC_FLUENCY_API_KEY");
        }
        let base = FluencyConfig {
            endpoint: "http://engine-base/v1".into(),
            model: "engine-model".into(),
            api_key: "engine-key".into(),
            timeout: Duration::from_secs(45),
            margin: 2.0,
        };
        let s = FluencyScorer::new(base).with_env_overrides();
        assert_eq!(s.config.endpoint, "http://engine-base/v1"); // 未设 → 保持基线
        assert_eq!(s.config.model, "f-model");
        assert_eq!(s.config.api_key, "engine-key");
        assert_eq!(s.config.timeout, Duration::from_secs(90));
        assert!((s.config.margin - 2.0).abs() < 1e-9); // 边际不被覆盖
        unsafe {
            std::env::remove_var("GEC_FLUENCY_MODEL");
            std::env::remove_var("GEC_FLUENCY_TIMEOUT_SECS");
        }
    }

    #[test]
    fn config_env_fallback() {
        // 无 GEC_FLUENCY_* 时回落 LLM_BASE_URL / 默认模型
        unsafe {
            std::env::set_var("LLM_BASE_URL", "http://10.0.0.9:4000/v1");
            std::env::remove_var("GEC_FLUENCY_ENDPOINT");
            std::env::remove_var("GEC_FLUENCY_MARGIN");
        }
        let c = FluencyConfig::from_env();
        assert_eq!(c.endpoint, "http://10.0.0.9:4000/v1");
        assert!((c.margin - 1.0).abs() < 1e-9);
        unsafe { std::env::remove_var("LLM_BASE_URL") };
    }

    // ---------- 蒸馏标量表(TableScorer) ----------

    /// 临时 LFTAB01 表:手工键值对写入临时文件
    fn temp_table(entries: &[(u64, f32)]) -> table::TableScorer {
        let dir = std::env::temp_dir().join(format!("gec-fluency-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 同进程内并发单测共享 process id:再加条目数 + 原子计数器防重名
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = dir.join(format!(
            "t{}-{}-{}.bin",
            std::process::id(),
            entries.len(),
            n
        ));
        let mut buf = Vec::new();
        buf.extend_from_slice(b"LFTAB01\0");
        buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        let mut ordered: Vec<(u64, f32)> = entries.to_vec();
        ordered.sort_by_key(|k| k.0);
        for (key, mean) in ordered {
            buf.extend_from_slice(&key.to_le_bytes());
            buf.extend_from_slice(&mean.to_le_bytes());
            buf.extend_from_slice(&1u32.to_le_bytes()); // count 占位
        }
        std::fs::write(&path, &buf).unwrap();
        let t = table::TableScorer::load(&path).expect("应能读回");
        assert_eq!(t.len(), entries.len());
        t
    }

    /// 与建表侧同口径的键(blake2b-8,w=0 无上下文层)
    fn key_w0(op: &str, src: &str, r: &str) -> u64 {
        use blake2::{Blake2b, Digest};
        use digest::typenum::U8;
        let canonical = format!("0\0\0{op}\0{src}\0{r}\0");
        let d = Blake2b::<U8>::digest(canonical.as_bytes());
        u64::from_le_bytes(d[..8].try_into().unwrap())
    }

    #[test]
    fn table_load_rejects_corrupt() {
        let dir = std::env::temp_dir();
        let path = dir.join("gec-fluency-corrupt.bin");
        std::fs::write(&path, b"LFTAB02\0\0\0\0\0\0").unwrap();
        assert!(table::TableScorer::load(&path).is_none(), "magic 不对应拒");
        // 尾部未对齐(多 1 字节)→ 损坏
        let mut buf = b"LFTAB01\0".to_vec();
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 13]);
        buf.push(0xFF);
        let p2 = dir.join("gec-fluency-trailing.bin");
        std::fs::write(&p2, &buf).unwrap();
        assert!(table::TableScorer::load(&p2).is_none(), "尾部未对齐应拒");
    }

    #[test]
    fn table_predict_depth_fallback_and_miss() {
        // w=0 字对规则层命中;未知编辑 → None
        let k = key_w0("R", "剑", "检");
        let t = temp_table(&[(k, 1.75)]);
        // w0 键在表内;预测路径:predict_edit 先查 w=3..0 四级,
        // w=0 命中 → Some(1.75)
        let src = "完善检剑检测体系。".as_bytes();
        // 「剑」在字符 3 → 字节 [9,12);剑→检 命中 w=0 键
        assert_eq!(std::str::from_utf8(&src[9..12]).ok(), Some("剑"));
        // 深键(带上下文)与 w0 键都不在表 → 全落空(表只有 w0 剑→检 一条时
        // 深键 w=3 先查也落空,回退到 w0 命中)

        let d = t.predict_edit(src, (9, 12), "R", "剑", "检").unwrap();
        assert!((d - 1.75).abs() < 1e-6);
        // 「检剑」字符 [2,4) 字节 [6,12):替换词组 → 字级分解 剑→检 命中
        // (未知词的分解子编辑若也落空则贡献 0,此处至少命中一条)
        let d2 = t.predict_edit(src, (6, 12), "R", "检剑", "检测");
        assert!(d2.is_some(), "词组分解应至少命中 剑→检 一条");
        // 完全落空且分解后子编辑仍落空 → None(未知不定案):
        // 「剑」→「铟」不在表内,分解后单子编辑整体落空 → 词组分解不可行
        assert!(t.predict_edit(src, (9, 12), "R", "剑", "铟").is_none());
    }

    #[test]
    fn table_predict_word_level_decomposition() {
        // 词组级「过分的喜欢→过分地喜欢」:字级 difflib 拆单字替换后查字级表
        // (同 common.char_diffs 口径:的/地/得 类语法修正)
        let k = key_w0("R", "的", "地");
        let t = temp_table(&[(k, 2.0)]);
        let src = "他有过分的喜欢。".as_bytes();
        // 「过分的喜欢」字符 [2,7) 字节 [6,21);分解出 的→地 单字替换命中
        let d = t
            .predict_edit(src, (6, 21), "R", "过分的喜欢", "过分地喜欢")
            .unwrap();
        assert!((d - 2.0).abs() < 1e-6, "词组分解应命中字级表,实得 {d}");
    }

    #[tokio::test]
    async fn review_with_table_settles_without_gateway() {
        // 表命中的定案带纯查分定案,不调网关(网关端点故意指向不存在的端口:
        // 若被调用会打分失败,断言 scored==0 即证明未调)
        let scorer = FluencyScorer::new(FluencyConfig {
            endpoint: "http://127.0.0.1:1/v1".into(),
            model: "mock".into(),
            api_key: String::new(),
            timeout: Duration::from_secs(2),
            margin: 1.0,
        });
        let k = key_w0("R", "剑", "测");
        let t = temp_table(&[(k, 1.5)]);
        let text = "完善检剑检测体系。";
        // 错误:检剑→检测(span 句内字节 [6,12));拆 剑→检 命中 +1.5 定案
        let mut errors = vec![shared_model::Error::new(
            "zh",
            "spelling",
            0.9,
            [6, 12],
            "检剑",
            Some("检测".into()),
            "剑→测",
        )];
        let report = review_errors_with_table(&scorer, text, &mut errors, Some(&t)).await;
        assert_eq!(report.table_settled, 1, "表命中定案带应纯查分定案");
        assert_eq!(report.scored, 0, "定案带不应调网关");
        assert_eq!(report.gray, 0);
        assert_eq!(errors.len(), 1);
    }

    #[tokio::test]
    async fn review_with_table_miss_falls_back_to_gateway() {
        // 表判不了(未知编辑)→ 回落网关打分(路由不拆):网关每 token logprob
        // 已知 → 应正常走网关定案/灰区
        let endpoint = mock_scorer(
            -1.0,
            std::sync::Arc::new(Mutex::new(Vec::new())),
            std::sync::Arc::new(Mutex::new(Vec::new())),
        )
        .await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        // 空表:所有编辑都落空
        let t = temp_table(&[]);
        assert!(t.is_empty());
        let text = "abcdef ghij.";
        let mut errors = vec![shared_model::Error::new(
            "zh",
            "spelling",
            0.9,
            [0, 2],
            "ab",
            Some("cd".into()),
            "替换修正",
        )];
        let report = review_errors_with_table(&scorer, text, &mut errors, Some(&t)).await;
        assert!(report.table_missed >= 1, "表判不了应记表落空");
        assert!(report.scored >= 1, "落空应回落网关打分");
        // 等长替换 → 网关 Δ=0 → 灰区(路由不拆)
        assert_eq!(report.gray, 1);
    }
}
#[cfg(test)]
mod live_tests {
    //! 实弹测试(默认跳过;`cargo test -p gec-core --lib live -- --ignored` 手动触发):
    //! 对真实网关跑试验 A 已验证的句对,断言修正文 Δ 符号为正;
    //! 并在完整级联(CascadeDetector + 真 LLM 引擎)上验证 ⑤ 流畅性复核的
    //! 剔错/保留行为。
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn live_gateway_fluency_delta() {
        let mut cfg = FluencyConfig::from_env();
        cfg.endpoint = std::env::var("GEC_FLUENCY_ENDPOINT")
            .unwrap_or_else(|_| "http://192.168.1.130:4000/v1".into());
        cfg.model = "Qwen4-35B-A3B".into();
        let scorer = FluencyScorer::new(cfg);
        let d = scorer
            .delta(
                "完善检剑检测体系，加强检验检测公共服务平台建设。",
                "完善检测体系，加强检验检测公共服务平台建设。",
            )
            .await
            .unwrap();
        assert!(d > 0.5, "剑→检 修正应显著更顺,Δ = {d}");
    }

    /// 固定错误集的假规则引擎(级联实弹用)
    struct FixedRule(Vec<shared_model::Error>);

    #[async_trait::async_trait]
    impl crate::detector::GECDetector for FixedRule {
        fn language(&self) -> &str {
            "zh"
        }
        async fn detect(
            &self,
            _text: &str,
        ) -> Result<Vec<shared_model::Error>, crate::detector::DetectorError> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    #[ignore]
    async fn live_cascade_fluency_review() {
        let base = std::env::var("GEC_FLUENCY_ENDPOINT")
            .unwrap_or_else(|_| "http://192.168.1.130:4000/v1".into());
        let key = std::env::var("GEC_FLUENCY_API_KEY").unwrap_or_default();
        let llm_cfg =
            crate::llm::LlmDetectConfig::from_parts(base, key, "Qwen4-35B-A3B", 60, "s", "u");
        let llm = crate::llm::LlmGecEngine::new("zh", llm_cfg);
        let text = "完善检剑检测体系，加强检验检测公共服务平台建设。";
        // 完善=bytes 0..6 检剑=6..12 检测=12..18
        let rule = FixedRule(vec![
            // 检剑→检测:试验验证 Δ 为正 → 应保留
            shared_model::Error::new(
                "zh",
                "spelling",
                0.9,
                [6, 12],
                "检剑",
                Some("检测".into()),
                "剑→测",
            ),
            // 检测→检测检测:句加长 2 字 → Δ 显著为负 → 应被 ⑤ 剔错
            shared_model::Error::new(
                "zh",
                "spelling",
                0.9,
                [12, 18],
                "检测",
                Some("检测检测".into()),
                "加长对照",
            ),
        ]);
        let engine = crate::engine::CascadeDetector::new("zh", std::sync::Arc::new(rule), None);
        use crate::engine::GecEngine;
        let outcome = engine
            .detect_level(text, 1, false, Some(&llm))
            .await
            .unwrap();
        let kept: Vec<&str> = outcome
            .errors
            .iter()
            .filter_map(|e| e.correction.as_deref())
            .collect();
        assert!(kept.contains(&"检测"), "好修正应被保留,实得 {kept:?}");
        assert!(
            !kept.contains(&"检测检测"),
            "差修正应被 ⑤ 剔错,实得 {kept:?}"
        );
        assert!(
            outcome
                .layers
                .iter()
                .any(|l| l.layer == shared_model::sources::FLUENCY),
            "⑤ 应入 layers 账本"
        );
    }
}
