//! 蜜度（校对通 / 铀媒）专用 adapter——按厂商**真实契约**实现。
//!
//! 契约来源：《智能校对和内容安全管理 Api 接口说明文档》（上海蜜度信息技术
//! 有限公司，对外 API 版；口径见 docs/PROVIDER_MIDU.md）。通用
//! [`RestAdapter`](crate::adapter::RestAdapter) 的 `Bearer + JSON` 形态与蜜度
//! 契约不符，故蜜度单独成模块，三处硬差异：
//!
//! 1. **鉴权**：OAuth2 三段式——`authorize` 换授权码（10 分钟有效）→
//!    `token` 换 `accessToken` → 业务调用。token 以**表单字段**下发（不是
//!    header），有效期内复用；上游回业务码 `30004`（token 过期）时重取一次。
//!    厂商明示「暂不支持 refreshToken」，故过期只能重走 authorize+token。
//! 2. **请求体**：`application/x-www-form-urlencoded`，不是 JSON。
//! 3. **成功判定**：HTTP 恒 200，成败看响应体里的 `code`（oauth 段 `"0000"`、
//!    校对段 `"200"`；文档示例里数字与字符串两种写法都出现过，故按串比对）。
//!
//! 能力口径（重要）：蜜度的能力项里只有**文字标点差错**一类能落进 LangFixer
//! zh 分类法。时政敏感、知识校验、自定义词诸项（belongId 8/122/105…118/
//! 2001-2007 等）**不属 GEC 分类法**，本 adapter 只送 [`GEC_ABILITY_IDS`]，
//! 上游若仍返回未勾选能力的条目则**跳过并计数**——分类法口径不因外部端点放宽
//! （见 EVAL_PROVIDERS.md §7）。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde_json::Value;

use crate::adapter::ProofreadProvider;
use crate::config::{ProviderEndpoint, ProviderIdentity, TypeMap};
use crate::types::{ExternalIssue, ProofreadScope, ProviderError};
use shared_model::error_types as et;

/// 蜜度开放平台 API 根（N02 表单预填；实例可覆盖）
pub const MIDU_API_ROOT: &str = "https://api-open-wx-www.yqt365.com";
const AUTHORIZE_PATH: &str = "/dataapp/api/oauth2/authorize";
const TOKEN_PATH: &str = "/dataapp/api/oauth2/token";
const CORRECT_PATH: &str = "/dataapp/api/umei/fw/open/wbjc/article_correct_external";

/// oauth 段成功码（文档：`code` "0000"-成功 其它-失败）
const OAUTH_OK: &str = "0000";
/// 校对段成功码（文档：`code` "200":成功，其他失败）
const CORRECT_OK: &[&str] = &["200", OAUTH_OK];
/// token 过期业务码：重取一次 token 后重试
const TOKEN_EXPIRED: &str = "30004";

/// token 提前刷新余量（秒）
const TOKEN_SKEW_SECS: u64 = 60;
/// `expireIn` 判定阈值：大于该值按**绝对 epoch 毫秒**理解（文档示例
/// `1541143120683` 即 2018-11 的时间戳，字段说明却写作「默认24小时」，
/// 故按绝对时刻处理；小于阈值才当相对时长）。
const EPOCH_MS_FLOOR: u64 = 1_000_000_000_000;

/// 送检能力值（= 响应侧 `type.belongId`）：只勾 LangFixer zh 分类法接得住的项。
/// 9 错别字词 / 31 多字 / 32 少字 / 35 语义重复 / 34 语序 / 39 量和单位 /
/// 36 数字 / 20 句式杂糅 / 21 标点。
/// 本批**固定**送这组：端点范围勾选（[`ProofreadScope`]）不影响蜜度送检项，
/// 以免勾选与能力值的对应关系未经实调就静默丢能力。
pub const GEC_ABILITY_IDS: [u32; 9] = [9, 31, 32, 35, 34, 39, 36, 20, 21];

/// belongId → LangFixer error_type（N02 可调 seed；键为十进制串）。
///
/// 24（句子查重）与 23（英文校对）的对应为**推测**，且不在默认送检项内，
/// 待实调校准后再决定是否纳入（见 docs/PROVIDER_MIDU.md §映射表）。
pub fn type_map() -> TypeMap {
    BTreeMap::from([
        ("9".to_string(), et::SPELLING.to_string()),
        ("31".to_string(), et::EXTRA_CHAR.to_string()),
        ("32".to_string(), et::MISSING_CHAR.to_string()),
        ("35".to_string(), et::SEMANTIC_DUP.to_string()),
        // 语序错误：zh 无独立常量，取分类法里的 word_order（ja 常量、语义同名）
        ("34".to_string(), et::WORD_ORDER.to_string()),
        ("39".to_string(), et::QUANTITY_UNIT.to_string()),
        ("36".to_string(), et::NUMERAL.to_string()),
        ("20".to_string(), et::BLEND.to_string()),
        ("21".to_string(), et::PUNCTUATION.to_string()),
        // 以下两项未默认送检，映射待实调校准
        ("24".to_string(), et::REDUNDANT_COMPONENT.to_string()),
        ("23".to_string(), et::GRAMMAR.to_string()),
    ])
}

/// [`GEC_ABILITY_IDS`] 的逗号分隔形态（`ability_ids` 表单字段）
pub fn ability_ids_csv(ids: &[u32]) -> String {
    ids.iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// 当前 epoch 毫秒
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// `expireIn` → 过期时刻（epoch 毫秒）；见 [`EPOCH_MS_FLOOR`]。
fn expire_at_ms(now: u64, expire_in: u64) -> u64 {
    if expire_in >= EPOCH_MS_FLOOR {
        expire_in
    } else {
        now.saturating_add(expire_in)
    }
}

/// 缓存的 accessToken
#[derive(Clone)]
struct CachedToken {
    access: String,
    expire_at_ms: u64,
}

/// 蜜度校对通 adapter（一个实例一个）。
pub struct MiduAdapter {
    label: String,
    /// API 根（scheme+host；业务路径由本模块常量给出）
    root: String,
    app_id: String,
    app_secret: String,
    ability_ids: String,
    client: reqwest::Client,
    token: Arc<Mutex<Option<CachedToken>>>,
    /// 上游返回但**未送检**能力的条目数（跳过计数的证据面）
    skipped: Arc<AtomicU64>,
}

impl MiduAdapter {
    /// 端点 `api_key` = appSecret，`app_id` = appId；`base_url` 留空回落到
    /// 身份模板的 `default_base_url`。
    pub fn new(endpoint: &ProviderEndpoint, identity: &ProviderIdentity) -> Self {
        let timeout = Duration::from_secs(endpoint.timeout_secs.max(1));
        #[allow(unused_mut)] // 非测试构建不走 no_proxy 分支（同 gec-core 先例）
        let mut builder = reqwest::Client::builder()
            .connect_timeout(timeout)
            .read_timeout(timeout);
        #[cfg(test)]
        {
            // 同 gec-core 先例：系统代理会干扰本机 mock 连接，仅测试构建绕开
            builder = builder.no_proxy();
        }
        let base = if endpoint.base_url.trim().is_empty() {
            identity.default_base_url.clone()
        } else {
            endpoint.base_url.clone()
        };
        Self {
            label: format!("{}@{}", identity.id, endpoint.id),
            root: Self::resolve_root(&base),
            app_id: endpoint.app_id.clone(),
            app_secret: endpoint.api_key.clone(),
            ability_ids: ability_ids_csv(&GEC_ABILITY_IDS),
            client: builder.build().unwrap_or_default(),
            token: Arc::new(Mutex::new(None)),
            skipped: Arc::new(AtomicU64::new(0)),
        }
    }

    /// 覆盖送检能力值（演练/扩展用；默认 [`GEC_ABILITY_IDS`]）。
    pub fn with_ability_ids(mut self, ids: &[u32]) -> Self {
        self.ability_ids = ability_ids_csv(ids);
        self
    }

    /// 已跳过的未送检能力条目数（累计）。
    pub fn skipped_out_of_scope(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
    }

    /// 允许把整条业务 URL 粘进 base_url：截回 API 根。
    fn resolve_root(url: &str) -> String {
        let trimmed = url.trim().trim_end_matches('/');
        match trimmed.find("/dataapp/api") {
            Some(idx) => trimmed[..idx].to_string(),
            None => trimmed.to_string(),
        }
    }

    /// 表单 POST → 响应 JSON（HTTP 层错误按通用口径映射）。
    async fn post_form(&self, path: &str, form: &[(&str, &str)]) -> Result<Value, ProviderError> {
        let url = format!("{}{}", self.root, path);
        // 与 RestAdapter 同口径：连接级失败（池化 keep-alive 被对端关闭）重试一次
        let req = self.client.post(&url).form(form);
        let map = |e: reqwest::Error| {
            if e.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::Unreachable(e.to_string())
            }
        };
        let resp = match req.try_clone() {
            Some(retry) => match req.send().await {
                Ok(r) => r,
                Err(e) if !e.is_timeout() => retry.send().await.map_err(map)?,
                Err(e) => return Err(map(e)),
            },
            None => req.send().await.map_err(map)?,
        };
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(ProviderError::Auth(format!("HTTP {status}")));
        }
        if !status.is_success() {
            let body: String = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            return Err(ProviderError::Http {
                status: status.as_u16(),
                body,
            });
        }
        resp.json()
            .await
            .map_err(|e| ProviderError::Malformed(format!("响应 JSON 解析失败: {e}")))
    }

    /// authorize + token 两步取新 token（无 refresh 可用，见模块注释）。
    async fn fetch_token(&self) -> Result<CachedToken, ProviderError> {
        if self.app_id.is_empty() || self.app_secret.is_empty() {
            return Err(ProviderError::Auth(
                "蜜度需 appId 与 appSecret（appId/appSecret 由商务开通；接口版需商务洽谈）".into(),
            ));
        }
        // 1) 授权码（10 分钟有效）
        let auth = self
            .post_form(
                AUTHORIZE_PATH,
                &[("appId", &self.app_id), ("responseType", "code")],
            )
            .await?;
        // 鉴权阶段的非成功码按**配置错误**处理（不计熔断）
        if code_str(&auth) != OAUTH_OK {
            return Err(ProviderError::Auth(format!(
                "authorize 失败 code={} msg={}",
                code_str(&auth),
                msg_str(&auth)
            )));
        }
        let code = auth
            .get("authorizeCode")
            .and_then(|o| o.get("authorizeCode"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ProviderError::Malformed("authorize 响应缺 authorizeCode".into()))?
            .to_string();
        // 2) accessToken
        let tok = self
            .post_form(
                TOKEN_PATH,
                &[
                    ("appId", &self.app_id),
                    ("appSecret", &self.app_secret),
                    ("grantType", "authorization_code"),
                    ("authorizeCode", &code),
                ],
            )
            .await?;
        if code_str(&tok) != OAUTH_OK {
            return Err(ProviderError::Auth(format!(
                "token 失败 code={} msg={}",
                code_str(&tok),
                msg_str(&tok)
            )));
        }
        let obj = tok
            .get("accessToken")
            .ok_or_else(|| ProviderError::Malformed("token 响应缺 accessToken".into()))?;
        let access = obj
            .get("accessToken")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ProviderError::Malformed("accessToken 响应缺 accessToken 字段".into()))?
            .to_string();
        let now = now_ms();
        let expire_in = obj
            .get("expireIn")
            .and_then(as_u64)
            // 缺省按文档「默认 24 小时」
            .unwrap_or(24 * 60 * 60 * 1000);
        Ok(CachedToken {
            access,
            expire_at_ms: expire_at_ms(now, expire_in),
        })
    }

    /// 取可用 token（命中缓存则复用）。
    async fn token(&self) -> Result<String, ProviderError> {
        // 先取快照再释放锁：不在 await 点持锁
        let cached = self.token.lock().unwrap().clone();
        if let Some(t) = cached
            && now_ms() + TOKEN_SKEW_SECS * 1000 < t.expire_at_ms
        {
            return Ok(t.access);
        }
        let fresh = self.fetch_token().await?;
        let access = fresh.access.clone();
        *self.token.lock().unwrap() = Some(fresh);
        Ok(access)
    }

    /// 校对接口单次调用（不做 token 重试）。
    async fn call_correct(
        &self,
        access: &str,
        text: &str,
    ) -> Result<Vec<ExternalIssue>, ProviderError> {
        let mut form: Vec<(&str, &str)> = vec![("accessToken", access), ("text", text)];
        if !self.ability_ids.is_empty() {
            form.push(("ability_ids", self.ability_ids.as_str()));
        }
        let body = self.post_form(CORRECT_PATH, &form).await?;
        let code = code_str(&body);
        if !CORRECT_OK.contains(&code.as_str()) {
            return Err(ProviderError::Business {
                code: if code.is_empty() {
                    "缺 code".into()
                } else {
                    code
                },
                msg: msg_str(&body),
            });
        }
        let arr = body
            .get("data")
            .and_then(|d| d.get("checklist"))
            .and_then(Value::as_array)
            .ok_or_else(|| ProviderError::Malformed("响应缺 data.checklist 数组".into()))?;
        let mut out = Vec::with_capacity(arr.len());
        let mut skipped_codes: Vec<String> = Vec::new();
        for item in arr {
            let obj = match item.as_object() {
                Some(o) => o,
                None => {
                    return Err(ProviderError::Malformed("checklist 项不是对象".into()));
                }
            };
            let belong = obj
                .get("type")
                .and_then(|t| t.get("belongId"))
                .map(value_str)
                .unwrap_or_default();
            // 未送检能力（时政敏感 / 知识校验 / 自定义词等）：跳过并计数
            let checked = belong
                .parse::<u32>()
                .map(|b| GEC_ABILITY_IDS.contains(&b))
                .unwrap_or(false);
            if !checked {
                skipped_codes.push(if belong.is_empty() {
                    "缺belongId".into()
                } else {
                    belong
                });
                continue;
            }
            let word = str_field(obj, "word");
            let start_units = obj.get("position").and_then(as_u64).unwrap_or(0) as usize;
            let mut len_units = obj.get("length").and_then(as_u64).unwrap_or(0) as usize;
            if len_units == 0 && !word.is_empty() {
                len_units = word.encode_utf16().count();
            }
            // 原文切片为准（不信任回显 word）
            let span = utf16_span_to_bytes(text, start_units, len_units);
            let action = obj
                .get("action")
                .and_then(|a| a.get("id"))
                .and_then(as_u64)
                .unwrap_or(0);
            let reference = match action {
                // 4 删除
                4 => String::new(),
                // 2 替换（缺省亦按 suggest）
                _ => obj
                    .get("suggest")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            };
            // 1 标记（无建议可替换）：不改写，回显原文
            let reference = if reference.is_empty() && action == 1 {
                text[span[0]..span[1]].to_string()
            } else {
                reference
            };
            out.push(ExternalIssue {
                span,
                src: text[span[0]..span[1]].to_string(),
                reference,
                type_code: belong,
                error_type: None,
            });
        }
        if !skipped_codes.is_empty() {
            self.skipped
                .fetch_add(skipped_codes.len() as u64, Ordering::Relaxed);
            tracing::warn!(
                endpoint = %self.label,
                skipped = skipped_codes.len(),
                codes = %skipped_codes.join("、"),
                "蜜度返回未送检能力的条目，已跳过（分类法口径不因外部端点放宽）"
            );
        }
        Ok(out)
    }
}

#[async_trait]
impl ProofreadProvider for MiduAdapter {
    fn id(&self) -> &str {
        &self.label
    }

    /// 蜜度协议不接受范围参数，`scope` 由 [`GEC_ABILITY_IDS`] 固定（见模块注释）。
    async fn proofread(
        &self,
        text: &str,
        _scope: &ProofreadScope,
    ) -> Result<Vec<ExternalIssue>, ProviderError> {
        let access = self.token().await?;
        match self.call_correct(&access, text).await {
            Err(ProviderError::Business { code, .. }) if code == TOKEN_EXPIRED => {
                // token 过期：重取一次并重试一次
                *self.token.lock().unwrap() = None;
                let fresh = self.token().await?;
                self.call_correct(&fresh, text).await
            }
            other => other,
        }
    }
}

/// JSON 标量 → 串（文档里同一字段字符串/数字两种写法都出现过）
fn value_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// 响应体的 `code` 字段 → 串
fn code_str(v: &Value) -> String {
    v.get("code").map(value_str).unwrap_or_default()
}

fn msg_str(v: &Value) -> String {
    for key in ["msg", "message"] {
        if let Some(Value::String(s)) = v.get(key)
            && !s.is_empty()
        {
            return s.clone();
        }
    }
    String::new()
}

fn str_field(obj: &serde_json::Map<String, Value>, key: &str) -> String {
    obj.get(key).map(value_str).unwrap_or_default()
}

/// 文档对同一字段常「字段说明写 String、示例写数字」两说（`code`/`expireIn`/
/// `position` 都是），故数值一律兼容两种写法。
fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 原文的 UTF-16 code unit 索引 → 字节偏移表。
///
/// 蜜度是 JS 侧口径：`position`/`length` 按 **UTF-16 code unit** 计。纯中文
/// （BMP）时 code unit == char，但 emoji / 生僻字是代理对，一个字符占两个
/// code unit——按 chars 换算会整体错位，故显式按 code unit 建表。
fn utf16_to_byte_map(text: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(text.len() + 1);
    let mut byte = 0usize;
    for ch in text.chars() {
        map.push(byte);
        if u32::from(ch) > 0xFFFF {
            // 代理对的第二半：落点在字符内部，切片前会被吸附到字符边界
            map.push(byte + 2);
        }
        byte += ch.len_utf8();
    }
    map.push(byte);
    map
}

/// 吸附到不超过 `i` 的最近字符边界
fn snap_to_boundary(text: &str, i: usize) -> usize {
    let mut i = i.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// UTF-16 `[start, start+len)` → 原文字节 span。
fn utf16_span_to_bytes(text: &str, start_units: usize, len_units: usize) -> [usize; 2] {
    let map = utf16_to_byte_map(text);
    let at = |i: usize| *map.get(i).unwrap_or_else(|| map.last().unwrap());
    let start = snap_to_boundary(text, at(start_units));
    let end = snap_to_boundary(text, at(start_units.saturating_add(len_units)));
    [start, end.max(start)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::midu_identity;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicI64, AtomicUsize};

    /// 蜜度契约 mock：oauth 两段 + 校对接口，带调用计数与响应脚本
    struct MockMidu {
        root: String,
        authorize_hits: Arc<AtomicUsize>,
        token_hits: Arc<AtomicUsize>,
        correct_hits: Arc<AtomicUsize>,
        last_text: Arc<Mutex<String>>,
        last_ability: Arc<Mutex<String>>,
        last_token: Arc<Mutex<String>>,
        /// 校对响应脚本（空 = 用默认响应）
        script: Arc<Mutex<VecDeque<Value>>>,
        /// token 有效期偏移（毫秒；负数 = 立刻过期）
        expire_delta_ms: Arc<AtomicI64>,
    }

    #[derive(Debug, serde::Deserialize)]
    struct MockForm {
        #[serde(default, rename = "accessToken")]
        access_token: Option<String>,
        #[serde(default, rename = "authorizeCode")]
        authorize_code: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default, rename = "ability_ids")]
        ability_ids: Option<String>,
    }

    async fn spawn(default_body: Value) -> MockMidu {
        let authorize_hits = Arc::new(AtomicUsize::new(0));
        let token_hits = Arc::new(AtomicUsize::new(0));
        let correct_hits = Arc::new(AtomicUsize::new(0));
        let last_text = Arc::new(Mutex::new(String::new()));
        let last_ability = Arc::new(Mutex::new(String::new()));
        let last_token = Arc::new(Mutex::new(String::new()));
        let script: Arc<Mutex<VecDeque<Value>>> = Arc::new(Mutex::new(VecDeque::new()));
        let default_body = Arc::new(default_body);
        let expire_delta_ms = Arc::new(AtomicI64::new(24 * 60 * 60 * 1000));

        let ax_a = authorize_hits.clone();
        let ax_t = token_hits.clone();
        let ax_script = script.clone();
        let ax_body = default_body.clone();
        let ax_hits = correct_hits.clone();
        let ax_text = last_text.clone();
        let ax_ability = last_ability.clone();
        let ax_token = last_token.clone();
        let ax_delta = expire_delta_ms.clone();

        let app = axum::Router::new()
            .route(
                AUTHORIZE_PATH,
                axum::routing::post(move |form: axum::Form<MockForm>| {
                    let hits = ax_a.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        // authorize 只带 appId / responseType
                        assert_eq!(form.text.as_deref(), None);
                        axum::Json(serde_json::json!({
                            "code": "0000",
                            "message": "请求正常响应",
                            "authorizeCode": { "authorizeCode": "authcode-1" }
                        }))
                    }
                }),
            )
            .route(
                TOKEN_PATH,
                axum::routing::post(move |form: axum::Form<MockForm>| {
                    let hits = ax_t.clone();
                    let delta = ax_delta.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        assert_eq!(form.authorize_code.as_deref(), Some("authcode-1"));
                        let n = hits.load(Ordering::SeqCst);
                        axum::Json(serde_json::json!({
                            "code": "0000",
                            "message": "请求正常响应",
                            "accessToken": {
                                // 文档示例是绝对 epoch 毫秒（非时长）
                                "accessToken": format!("tok-{n}"),
                                "expireIn": (now_ms() as i64 + delta.load(Ordering::SeqCst)) as u64,
                                "refreshToken": "unused"
                            }
                        }))
                    }
                }),
            )
            .route(
                CORRECT_PATH,
                axum::routing::post(move |form: axum::Form<MockForm>| {
                    let hits = ax_hits.clone();
                    let script = ax_script.clone();
                    let body = ax_body.clone();
                    let text = ax_text.clone();
                    let ability = ax_ability.clone();
                    let token = ax_token.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        *text.lock().unwrap() = form.text.clone().unwrap_or_default();
                        *ability.lock().unwrap() = form.ability_ids.clone().unwrap_or_default();
                        *token.lock().unwrap() = form.access_token.clone().unwrap_or_default();
                        let next = script.lock().unwrap().pop_front();
                        axum::Json(next.unwrap_or_else(|| (*body).clone()))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        MockMidu {
            root: format!("http://{addr}"),
            authorize_hits,
            token_hits,
            correct_hits,
            last_text,
            last_ability,
            last_token,
            script,
            expire_delta_ms,
        }
    }

    /// 一条多字（31 → extra_char）+ 一条错别字（9 → spelling）
    fn checklist_body() -> Value {
        serde_json::json!({
            "code": "200",
            "msg": "success",
            "data": { "checklist": [
                {
                    "word": "天",
                    "wordHtml": "天",
                    "explanation": "多字词任务，【天】可能为多余的字或词",
                    "type": { "id": 531, "belongId": 31, "name": "多字词", "desc": "多字词" },
                    "action": { "id": 4 },
                    "suggest": [""],
                    "context": "今天天起",
                    "position": 2,
                    "length": 1,
                    "source": 7,
                    "um_error_level": 2
                },
                {
                    "word": "以经",
                    "type": { "id": 901, "belongId": 9, "name": "错别字、词" },
                    "action": { "id": 2 },
                    "suggest": ["已经"],
                    "position": 6,
                    "length": 2
                }
            ]},
            "umeiTransactionId": "7221247a23c1ae31"
        })
    }

    fn endpoint(root: &str) -> ProviderEndpoint {
        ProviderEndpoint {
            id: "t".into(),
            identity: "midu".into(),
            base_url: root.into(),
            app_id: "app-1".into(),
            api_key: "secret-1".into(),
            compat: None,
            request_text_field: "text".into(),
            request_scope_field: String::new(),
            scope: ProofreadScope::default(),
            timeout_secs: 5,
            breaker: Default::default(),
            enabled: true,
            gate_passed: false,
        }
    }

    fn adapter(root: &str) -> MiduAdapter {
        MiduAdapter::new(&endpoint(root), &midu_identity())
    }

    #[test]
    fn expire_in_absolute_vs_relative() {
        let now = 1_800_000_000_000;
        // 文档示例值：绝对 epoch 毫秒，直接当过期时刻
        assert_eq!(expire_at_ms(now, 1_541_143_120_683), 1_541_143_120_683);
        // 小于阈值才按相对时长
        assert_eq!(expire_at_ms(now, 86_400_000), now + 86_400_000);
    }

    #[test]
    fn utf16_positions_become_byte_spans() {
        // 纯中文：code unit == char
        let text = "今天天起";
        assert_eq!(utf16_span_to_bytes(text, 2, 1), [6, 9]);
        // 代理对：emoji 占 2 个 code unit、4 个字节
        let text = "好😀天错";
        // code unit 0=好, 1..2=😀, 3=天
        assert_eq!(utf16_span_to_bytes(text, 3, 1), [7, 10]);
        // 落在代理对内部时吸附到字符边界（不得切坏 UTF-8）
        let mid = utf16_span_to_bytes(text, 2, 1);
        assert!(text.is_char_boundary(mid[0]) && text.is_char_boundary(mid[1]));
    }

    #[test]
    fn resolve_root_accepts_full_business_url() {
        assert_eq!(
            MiduAdapter::resolve_root("https://api-open-wx-www.yqt365.com/"),
            "https://api-open-wx-www.yqt365.com"
        );
        assert_eq!(
            MiduAdapter::resolve_root(&format!("{MIDU_API_ROOT}{CORRECT_PATH}")),
            MIDU_API_ROOT
        );
    }

    #[tokio::test]
    async fn oauth_two_step_then_proofread() {
        let mock = spawn(checklist_body()).await;
        let a = adapter(&mock.root);
        let issues = a
            .proofread("今天天起，他以经走了", &ProofreadScope::default())
            .await
            .unwrap();
        assert_eq!(mock.authorize_hits.load(Ordering::SeqCst), 1);
        assert_eq!(mock.token_hits.load(Ordering::SeqCst), 1);
        // token 走表单字段而非 header
        assert_eq!(*mock.last_token.lock().unwrap(), "tok-1");
        assert_eq!(*mock.last_text.lock().unwrap(), "今天天起，他以经走了");
        assert_eq!(
            *mock.last_ability.lock().unwrap(),
            ability_ids_csv(&GEC_ABILITY_IDS)
        );
        assert_eq!(issues.len(), 2);
        // 「天」→ 删除建议（action 4）
        assert_eq!(issues[0].span, [6, 9]);
        assert_eq!(issues[0].src, "天");
        assert_eq!(issues[0].reference, "");
        assert_eq!(issues[0].type_code, "31");
        // 「以经」→ 建议「已经」，src 以原文切片为准
        assert_eq!(issues[1].src, "以经");
        assert_eq!(issues[1].reference, "已经");
        assert_eq!(issues[1].type_code, "9");
    }

    #[tokio::test]
    async fn token_reused_within_validity() {
        let mock = spawn(checklist_body()).await;
        let a = adapter(&mock.root);
        a.proofread("今天天起", &ProofreadScope::default())
            .await
            .unwrap();
        a.proofread("他己经走了", &ProofreadScope::default())
            .await
            .unwrap();
        assert_eq!(mock.correct_hits.load(Ordering::SeqCst), 2);
        assert_eq!(
            mock.token_hits.load(Ordering::SeqCst),
            1,
            "有效期内不得重复取 token"
        );
    }

    #[tokio::test]
    async fn expired_token_refreshes_and_retries_once() {
        let mock = spawn(checklist_body()).await;
        // 第一次校对回 30004（token 过期），第二次成功
        mock.script.lock().unwrap().push_back(serde_json::json!({
            "code": "30004",
            "msg": "access_token已过期"
        }));
        let a = adapter(&mock.root);
        let issues = a
            .proofread("今天天起", &ProofreadScope::default())
            .await
            .unwrap();
        assert_eq!(issues.len(), 2);
        assert_eq!(
            mock.token_hits.load(Ordering::SeqCst),
            2,
            "过期后须重走取 token"
        );
        assert_eq!(mock.correct_hits.load(Ordering::SeqCst), 2, "只重试一次");
        assert_eq!(*mock.last_token.lock().unwrap(), "tok-2");
    }

    #[tokio::test]
    async fn expired_expiry_triggers_refresh_without_retry() {
        // expireIn 已是过去时刻：每次调用前自行重取（不等 30004）
        let mock = spawn(checklist_body()).await;
        mock.expire_delta_ms.store(-60_000, Ordering::SeqCst);
        let a = adapter(&mock.root);
        a.proofread("今天天起", &ProofreadScope::default())
            .await
            .unwrap();
        a.proofread("今天天起", &ProofreadScope::default())
            .await
            .unwrap();
        assert_eq!(mock.token_hits.load(Ordering::SeqCst), 2);
        assert_eq!(mock.authorize_hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn business_code_maps_to_business_error() {
        let mock = spawn(serde_json::json!({
            "code": "30001",
            "msg": "超出当日字数限制",
            "data": null
        }))
        .await;
        let a = adapter(&mock.root);
        let err = a
            .proofread("今天天起", &ProofreadScope::default())
            .await
            .unwrap_err();
        match &err {
            ProviderError::Business { code, msg } => {
                assert_eq!(code, "30001");
                assert_eq!(msg, "超出当日字数限制");
            }
            other => panic!("{other:?}"),
        }
        assert!(err.counts_for_breaker());
    }

    #[tokio::test]
    async fn missing_credentials_are_auth_error_not_http() {
        let mock = spawn(checklist_body()).await;
        let mut ep = endpoint(&mock.root);
        ep.app_id.clear();
        let a = MiduAdapter::new(&ep, &midu_identity());
        let err = a
            .proofread("x", &ProofreadScope::default())
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Auth(_)), "{err:?}");
        assert!(
            !err.counts_for_breaker(),
            "缺凭据是配置错误，不得拖开熔断器"
        );
        assert_eq!(mock.authorize_hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn wrong_credentials_report_auth_reason() {
        let mock = spawn(checklist_body()).await;
        let mut ep = endpoint(&mock.root);
        ep.app_id.clear();
        ep.api_key.clear();
        let rep = crate::runtime::EndpointRuntime::new(ep, midu_identity())
            .probe(false, "今天天起")
            .await;
        assert!(!rep.ok && !rep.can_go_live);
        assert!(
            rep.error.as_deref().unwrap_or_default().contains("appId"),
            "{:?}",
            rep.error
        );
    }

    #[tokio::test]
    async fn unchecked_ability_entries_are_skipped_and_counted() {
        let mut body = checklist_body();
        // 追加一条涉政敏感（105）——分类法不认，必须跳过而非进未映射
        body["data"]["checklist"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "word": "某组织",
                "type": { "belongId": 105, "name": "涉国家统一、主权和领土完整" },
                "action": { "id": 1 },
                "suggest": [],
                "position": 0,
                "length": 3
            }));
        let mock = spawn(body).await;
        let a = adapter(&mock.root);
        let mut issues = a
            .proofread("今天天起，他以经走了", &ProofreadScope::default())
            .await
            .unwrap();
        assert_eq!(issues.len(), 2, "未送检能力的条目不得混进结果");
        assert_eq!(a.skipped_out_of_scope(), 1);
        // 身份 type_map 已把送检项全覆盖 ⇒ E6 探测可上线
        crate::runtime::apply_mapping(&mut issues, &midu_identity().type_map);
        let rep = crate::runtime::type_report(&issues);
        assert!(rep.unmapped.is_empty(), "{rep:?}");
        assert_eq!(rep.exact, 2);
    }

    #[tokio::test]
    async fn probe_roundtrip_with_midu_identity_can_go_live() {
        let mock = spawn(checklist_body()).await;
        let rep = crate::runtime::probe_draft(
            &endpoint(&mock.root),
            &midu_identity(),
            false,
            "今天天起，他以经走了",
        )
        .await;
        assert!(rep.ok, "{:?}", rep.error);
        assert!(rep.can_go_live, "{:?}", rep.reasons);
        assert_eq!(rep.types.total, 2);
        assert!(rep.types.unmapped.is_empty());
    }

    #[test]
    fn type_map_keys_cover_checked_abilities() {
        let map = type_map();
        for id in GEC_ABILITY_IDS {
            let key = id.to_string();
            let mapped = map.get(&key).unwrap_or_else(|| panic!("{key} 未映射"));
            // 映射值必须是分类法字符串（否则 E6 canonical/exact 口径失真）
            assert!(
                crate::mapping::canonical_types().contains(&mapped.as_str()),
                "{key} → {mapped} 不是分类法类型"
            );
        }
    }

    #[test]
    fn zero_length_and_root_defaults() {
        // position 到位但 length=0 且 word 为空 → 空 span（不虚报长度）
        assert_eq!(utf16_span_to_bytes("今天天起", 0, 0), [0, 0]);
        // base_url 留空回落到身份模板的 default_base_url
        let mut ep = endpoint("");
        ep.base_url = String::new();
        let a = MiduAdapter::new(&ep, &midu_identity());
        assert_eq!(a.root, MIDU_API_ROOT);
        assert_eq!(a.ability_ids, ability_ids_csv(&GEC_ABILITY_IDS));
    }
}
