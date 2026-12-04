//! site-patrol —— 授权站群定向巡检（ROADMAP 轨道 G，盲测语料采集前置）。
//!
//! 边界（务必遵守）：
//! - 只巡检 `sites.json` 中登记且 `authorized=true` 的站点；不做通用抓取。
//! - 巡检结果（results/state/reports）**只存 url / sha / sig / 摘要**，
//!   不落页面正文；正文只在 `export` 时按需重抓，且导出目录 gitignore。
//! - 导出产物用途是**盲测评测集原料**，不是训练语料。
//!
//! 命令：
//! - `add`    登记站点
//! - `run`    巡检一轮（枚举页面 → 快筛 → 与上次 state 差分 → 报告）；
//!   `--deep` 把每页正文送服务端 `/gec/detect` 完整审校（规则→L3→决策→LLM 灰区
//!   复查）代替本地快筛，需 LANGFIXER_ADMIN_TOKEN，见 detect_endpoint
//! - `report` 打印站点状态摘要与最近报告路径
//! - `export` 重抓正文写 `pages.jsonl` + `meta.json` 到指定目录（交 cec-corpus 过门）
//! - `probe`  登记判形：取首页（trs 判形必要时再取 1 个栏目页）输出登记候选
//!   JSON；只出 url/统计元数据，不落正文（管理台登记未指定形态时后台调它）

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use chrono::Local;
use regex::Regex;
use serde::{Deserialize, Serialize};

use gec_zh::rules::{Lexicon, detect_local};
use shared_model::Error as GecError;

// ---------------------------------------------------------------- 常量

/// 相邻请求间隔（串行抓取纪律）
const FETCH_INTERVAL: Duration = Duration::from_millis(300);
/// 单页抓取超时
const FETCH_TIMEOUT: &str = "30";
/// 深度检测单页调用超时（灰区句要走 LLM 外呼，比抓页宽得多）
const DETECT_TIMEOUT: &str = "240";
/// 分页 enumeration 上限（防御性）
const MAX_LIST_PAGES_DEFAULT: usize = 30;
/// 死页签名：短文本命中即判死页
const DEAD_SIGS: &[&str] = &["没有办法找到", "页面不存在", "您访问的页面"];
/// 正文最短长度，低于此值不做快筛（壳页/死页/纯导航页）
const MIN_BODY_CHARS: usize = 120;

fn now_date() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}
fn now_run_id() -> String {
    Local::now().format("%Y%m%d-%H%M%S").to_string()
}

// ---------------------------------------------------------------- 数据形状

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Site {
    domain: String,
    #[serde(default)]
    scheme: String, // 空 = 先 https 后 http 自动降级
    shape: String, // trs_index | id_sweep
    #[serde(default)]
    columns: Vec<String>,
    #[serde(default)]
    article_re: String,
    #[serde(default)]
    url_template: String, // id_sweep 用，含 {id}
    #[serde(default)]
    seeds: Vec<String>, // link_seed 用：列表页绝对 URL 列表
    #[serde(default)]
    id_range: Vec<u64>, // id_sweep 用 [start, end]
    #[serde(default)]
    max_pages: usize,
    #[serde(default)]
    authorized: bool,
    #[serde(default)]
    note: String,
    #[serde(default)]
    added: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PageState {
    sha: String,
    sigs: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SiteState {
    /// url -> 页面状态
    pages: BTreeMap<String, PageState>,
    /// 已判「已修复」的 sig（再次出现即回归）
    resolved: BTreeSet<String>,
    last_run: String,
    /// 上一轮检出的模式：""（老 state，按快检算）| quick | deep。
    /// 模式切换轮不判「已修复」——深度轮的 LLM 灰区 sig 在快检轮天然消失，
    /// 照常差分会被批量误判已修复、再下轮批量误判回归。
    #[serde(default)]
    mode: String,
}

// ---------------------------------------------------------------- 工具

fn fnv64a(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// curl 抓取：返回 (http_code, body_bytes, 重定向落点 URL)；curl 失败返回 None
fn fetch(url: &str, ua: Option<&str>) -> Option<(u16, Vec<u8>, String)> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sL")
        .arg("--max-time")
        .arg(FETCH_TIMEOUT)
        .arg("--output")
        .arg("-")
        .arg("--write-out")
        .arg("\n__HTTP_%{http_code}\n__URL_%{url_effective}")
        // 裸 curl UA 会被不少政府站直接拒；默认亮明身份，--ua 可覆盖
        .arg("-A")
        .arg(ua.unwrap_or("Mozilla/5.0 (compatible; LangFixerPatrol/1.0)"));
    cmd.arg(url);
    let out = cmd.output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let idx = stdout.rfind("\n__HTTP_")?;
    let rest = &stdout[idx + 8..];
    let uidx = rest.rfind("\n__URL_")?;
    let code: u16 = rest[..uidx].trim().parse().ok()?;
    let final_url = rest[uidx + 7..].trim().to_string();
    let body = stdout[..idx].as_bytes().to_vec();
    Some((code, body, final_url))
}

/// 抓 + 解码；非 UTF-8（GB18030 等）自动回退，解不出才 Err
fn fetch_text(url: &str, ua: Option<&str>) -> Result<(u16, String), String> {
    fetch_text_ex(url, ua).map(|(c, s, _)| (c, s))
}
/// 同 fetch_text，另带回重定向落点 URL（落点域校验用）
fn fetch_text_ex(url: &str, ua: Option<&str>) -> Result<(u16, String, String), String> {
    // 只走 http(s)：curl 吃 file:// 等 scheme 会把本地文件读进巡检面
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("仅支持 http(s) URL".into());
    }
    let (code, body, final_url) = match fetch(url, ua) {
        Some(v) => v,
        None => return Err("curl失败".into()),
    };
    match decode_body(&body) {
        Some(s) => Ok((code, s, final_url)),
        None => Err(format!("解码失败(http {code})")),
    }
}
/// UTF-8/BOM 直通；失败嗅探 meta charset；无声明或未知声明用 GB18030 兑底
/// （中文站群常见无声明 GBK 页，windows-1252 乱码会污染检测）
fn decode_body(bytes: &[u8]) -> Option<String> {
    if let Some(s) = bytes.strip_prefix("\u{feff}".as_bytes()) {
        return std::str::from_utf8(s).ok().map(str::to_string);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Some(s.to_string());
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let re = Regex::new(r#"charset\s*=\s*["']?([a-z0-9_\-]+)"#).unwrap();
    if let Some(c) = re.captures(&head) {
        if let Some(enc) = encoding_rs::Encoding::for_label(c[1].as_bytes()) {
            // 未知声明对中文站也比 windows-1252 更可能是 GBK 系
            let enc = if enc == encoding_rs::WINDOWS_1252 {
                encoding_rs::GB18030
            } else {
                enc
            };
            return Some(enc.decode(bytes).0.into_owned());
        }
    }
    Some(encoding_rs::GB18030.decode(bytes).0.into_owned())
}

/// 深度检测入口 URL 派生（纯函数便于单测）：GEC_PATROL_DETECT_URL 优先；
/// 否则由 LANGFIXER_BIND（host:port）拼，通配绑定回环化；再缺省 127.0.0.1:PORT。
fn detect_url_from(lookup: impl Fn(&str) -> Option<String>) -> String {
    if let Some(u) = lookup("GEC_PATROL_DETECT_URL") {
        return u;
    }
    let authority = lookup("LANGFIXER_BIND")
        .filter(|b| !b.is_empty())
        .map(|b| {
            if b.starts_with("0.0.0.0") || b.starts_with("[::]") || b.starts_with(":") {
                let port = b.rsplit(':').next().unwrap_or("4801").to_string();
                format!("127.0.0.1:{port}")
            } else {
                b
            }
        })
        .unwrap_or_else(|| {
            format!(
                "127.0.0.1:{}",
                lookup("PORT").unwrap_or_else(|| "4801".into())
            )
        });
    format!("http://{authority}/gec/detect")
}

/// 深度检测入口 + 管理凭证；token 缺失直接报错（拒跑比每页超时诚实）。
fn detect_endpoint() -> Result<(String, String), String> {
    let url = detect_url_from(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    let token = std::env::var("LANGFIXER_ADMIN_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Err(
            "未配置 LANGFIXER_ADMIN_TOKEN：深度检查要用服务端管理凭证调用 /gec/detect（不占用户配额）"
                .into(),
        );
    }
    Ok((url, token))
}

/// 深度检测请求体：level 固定 2（产品页「标准检查」档）。缺省 level=1 下
/// L3 与 ③-T 灰区定向复查的门控（level≥2）都不参与，「深度」会退化成
/// 规则+决策模型、一次 LLM 都不调；level 3 全文 LLM 对巡检过重。
/// 纯函数便于单测钉死这个字段。
fn deep_request(text: &str) -> serde_json::Value {
    serde_json::json!({ "lang": "zh", "text": text, "level": 2 })
}

/// 深度检查：把页面正文 POST 给服务端 /gec/detect 完整审校管线（level 2：
/// L3 特征门控 + ③-T 灰区句 LLM 定向复查）。失败返回 Err
/// 由调用侧计入失败页——**不静默回退本地快筛**：快筛 sig 混进深度账本比缺一页
/// 入账更有误导性。HTTP 走 curl（与本文件 fetch 同一形态，不引异步依赖）。
fn detect_deep(text: &str, url: &str, token: &str) -> Result<Vec<GecError>, String> {
    use std::io::Write;
    use std::process::Stdio;
    let body = deep_request(text).to_string();
    let mut child = Command::new("curl")
        .arg("-s")
        .arg("--max-time")
        .arg(DETECT_TIMEOUT)
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg("Content-Type: application/json")
        .arg("-H")
        .arg(format!("Authorization: Bearer {token}"))
        .arg("--data-binary")
        .arg("@-")
        .arg("--output")
        .arg("-")
        .arg("--write-out")
        .arg("\n__HTTP_%{http_code}")
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl 启动失败: {e}"))?;
    child
        .stdin
        .as_mut()
        .ok_or_else(|| "curl stdin 不可用".to_string())?
        .write_all(body.as_bytes())
        .map_err(|e| format!("正文写入失败: {e}"))?;
    let out = child
        .wait_with_output()
        .map_err(|e| format!("curl 等待失败: {e}"))?;
    if !out.status.success() {
        return Err(format!("curl 退出码 {:?}", out.status.code()));
    }
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let idx = stdout
        .rfind("\n__HTTP_")
        .ok_or_else(|| "detect 响应缺少状态行".to_string())?;
    let code: u16 = stdout[idx + 8..]
        .trim()
        .parse()
        .map_err(|_| "detect 状态行解析失败".to_string())?;
    let resp = &stdout[..idx];
    if code != 200 {
        return Err(format!(
            "http {code}: {}",
            resp.chars().take(160).collect::<String>()
        ));
    }
    let v: serde_json::Value =
        serde_json::from_str(resp).map_err(|e| format!("detect 响应解析失败: {e}"))?;
    serde_json::from_value(
        v.get("errors")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([])),
    )
    .map_err(|e| format!("detect errors 解析失败: {e}"))
}

/// 是否「模式切换轮」：上一轮的模式与本轮不同。mode 字段上线前的老 state
/// 缺该字段（空串），当时只有快检一种跑法，故空串按 quick 参与判定：
/// 真·首轮账本本为空无所调；老 state 账本里挂的是快检 sig，切深度必须
/// 重检，否则深度轮静默复用快检账本、一次 LLM 都不调（生产实踩）。
fn mode_switch_round(prev_mode: &str, mode_now: &str) -> bool {
    let prev = if prev_mode.is_empty() {
        "quick"
    } else {
        prev_mode
    };
    prev != mode_now
}

fn url_host(u: &str) -> Option<&str> {
    let rest = u.split_once("://")?.1;
    Some(rest.split(['/', '?', '#']).next()?.split('@').next_back()?)
}
/// host 就是本站或本站子域；防 evil-a.cn / a.cn.evil.com 前缀后缀花招
fn host_in_site(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// 全局串行锁：面板任务与人肉 CLI 撞车时 state 会互相覆盖，先到先得。
/// 持有者已死（文件里 pid 不存在）则可抢占；锁文件随进程退出自然变陈旧。
fn acquire_run_lock() -> Option<fs::File> {
    fs::create_dir_all(root()).ok()?;
    let p = root().join(".run.lock");
    for fresh in [true, false] {
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                use std::io::Write;
                let _ = writeln!(f, "{}", std::process::id());
                return Some(f);
            }
            Err(_) if !fresh => return None,
            Err(_) => {
                let dead = fs::read_to_string(&p)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .map(|pid| !pid_alive(pid))
                    .unwrap_or(true);
                if !dead {
                    return None;
                }
                let _ = fs::remove_file(&p);
            }
        }
    }
    None
}

fn pid_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = match tail.find(';') {
            Some(e) if e <= 10 => e,
            _ => {
                out.push('&');
                rest = tail;
                continue;
            }
        };
        let ent = &tail[..end];
        let rep = match ent {
            "amp" => Some("&".to_string()),
            "lt" => Some("<".to_string()),
            "gt" => Some(">".to_string()),
            "quot" => Some("\"".to_string()),
            "apos" => Some("'".to_string()),
            "nbsp" => Some(" ".to_string()),
            "ldquo" => Some("“".to_string()),
            "rdquo" => Some("”".to_string()),
            "lsquo" => Some("‘".to_string()),
            "rsquo" => Some("’".to_string()),
            "mdash" => Some("—".to_string()),
            "ndash" => Some("–".to_string()),
            "hellip" => Some("…".to_string()),
            "middot" => Some("·".to_string()),
            _ => None,
        };
        match rep {
            Some(r) => out.push_str(&r),
            None => {
                if let Some(hex) = ent.strip_prefix("#x").or(ent.strip_prefix("#X")) {
                    if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    } else {
                        out.push_str(&format!("&{ent};"));
                    }
                } else if let Some(dec) = ent.strip_prefix('#') {
                    if let Some(c) = dec.parse::<u32>().ok().and_then(char::from_u32) {
                        out.push(c);
                    } else {
                        out.push_str(&format!("&{ent};"));
                    }
                } else {
                    out.push_str(&format!("&{ent};"));
                }
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// HTML -> 正文近似文本：剥 script/style/注释/标签，解实体，压空白
fn html_to_text(html: &str) -> String {
    let re = Regex::new(
        r"(?is)<script[^>]*>.*?</script>|<style[^>]*>.*?</style>|<noscript[^>]*>.*?</noscript>|<template[^>]*>.*?</template>|<!--.*?-->|<nav[^>]*>.*?</nav>|<header[^>]*>.*?</header>|<footer[^>]*>.*?</footer>",
    )
    .unwrap();
    let s = re.replace_all(html, " ");
    let re_tag = Regex::new(r"<[^>]+>").unwrap();
    let s = re_tag.replace_all(&s, " ");
    let s = decode_entities(&s);
    let re_ws = Regex::new(r"\s+").unwrap();
    re_ws.replace_all(&s, " ").trim().to_string()
}

fn page_title(html: &str) -> String {
    Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .unwrap()
        .captures(html)
        .map(|c| decode_entities(html_to_text(&c[1]).trim()))
        .unwrap_or_default()
}

/// 死页：短文本命中签名
fn is_dead(text: &str) -> bool {
    if text.chars().count() >= 400 {
        return false;
    }
    if DEAD_SIGS.iter().any(|s| text.contains(s)) {
        return true;
    }
    // 404 从严：正文里单独出现数字 404（如「404 页报告」）不得判死页
    Regex::new(
        r"(?i)404\s*(not\s+found|错误|出错|页面无法访问)|(页面|访问|此链接)[^0-9]{0,12}404|错误码?[:：]?\s*404",
    )
    .unwrap()
    .is_match(text)
}

/// 归一原文：压空白后的全文（60 字截断前缀展示用，指纹用全文保稳定）
fn norm_full(original: &str) -> String {
    let re_ws = Regex::new(r"\s+").unwrap();
    re_ws.replace_all(original, " ").trim().to_string()
}
/// sig = type|rule_id|归一原文(截 60)|原文指纹（fnv8）；指纹消掉 60 字截断
/// 把同前缀不同错误合并漏报的问题；旧 state 无指纹的按 legacy 双口径对齐
fn sig_new(t: &str, r: Option<&str>, original: &str) -> String {
    let nf = norm_full(original);
    let norm: String = nf.chars().take(60).collect();
    format!(
        "{t}|{}|{norm}|h{}",
        r.unwrap_or("-"),
        &fnv64a(nf.as_bytes())[..8]
    )
}
/// 旧口径 sig（截 60 无指纹）：仅用于迁移轮对齐历史 state
fn sig_legacy(t: &str, r: Option<&str>, original: &str) -> String {
    format!(
        "{t}|{}|{}",
        r.unwrap_or("-"),
        norm_full(original).chars().take(60).collect::<String>()
    )
}
fn make_sig(e: &GecError) -> String {
    sig_new(&e.error_type, e.rule_id.as_deref(), &e.original)
}
fn make_sig_legacy(e: &GecError) -> String {
    sig_legacy(&e.error_type, e.rule_id.as_deref(), &e.original)
}
/// 新口径 sig 尾部带 |h+8hex 指纹段
fn has_fp(s: &str) -> bool {
    match s.rsplit_once('|') {
        Some((_, t)) => {
            t.len() == 9 && t.as_bytes()[0] == b'h' && t[1..].bytes().all(|b| b.is_ascii_hexdigit())
        }
        None => false,
    }
}
/// 新口径 sig 去指纹段 = 它的旧口径别名（对齐历史 state 用）
fn strip_fp(s: &str) -> Option<&str> {
    if has_fp(s) {
        s.rsplit_once('|').map(|(p, _)| p)
    } else {
        None
    }
}

/// page --json：单条错误的整改建议条目（供管理台「处理建议」视图）。
/// 页面正文只在进程内存中流转，不落盘（与巡检零正文边界一致）。
fn issue_json(text: &str, e: &GecError) -> serde_json::Value {
    let original: String = e.original.chars().take(120).collect();
    serde_json::json!({
        "type": e.error_type,
        "rule_id": e.rule_id,
        "message": e.message,
        "original": original,
        "suggestion": e.correction.clone().unwrap_or_default(),
        "context": context_of(text, e.span),
    })
}

/// 错误处上下文：前文 40 字 + ⟦错误原文⟧ + 后文 40 字（面板据此高亮展示）
fn context_of(text: &str, span: [usize; 2]) -> String {
    let mut s = span[0].min(text.len());
    let mut e = span[1].min(text.len());
    while s > 0 && !text.is_char_boundary(s) {
        s -= 1;
    }
    while e < text.len() && !text.is_char_boundary(e) {
        e += 1;
    }
    if s > e {
        return String::new();
    }
    let mut left: String = text[..s].chars().rev().take(40).collect();
    left = left.chars().rev().collect();
    let right: String = text[e..].chars().take(40).collect();
    format!("…{left}⟦{}⟧{right}…", &text[s..e])
}

fn absolutize(base_url: &str, href: &str) -> Option<String> {
    let re = Regex::new(r"^(https?)://([^/]+)(/.*)?$").unwrap();
    let cap = re.captures(base_url)?;
    let (scheme, host) = (cap[1].to_string(), cap[2].to_string());
    let href = href.trim();
    if href.starts_with('#')
        || href.to_lowercase().starts_with("javascript:")
        || href.to_lowercase().starts_with("mailto:")
        || href.to_lowercase().starts_with("tel:")
        || href.to_lowercase().starts_with("data:")
    {
        return None;
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    if href.starts_with("//") {
        return Some(format!("{scheme}:{href}"));
    }
    if href.starts_with('/') {
        return Some(format!("{scheme}://{host}{href}"));
    }
    // 相对：以 base 的目录为根
    let dir = cap
        .get(3)
        .map(|m| {
            let p = m.as_str();
            match p.rfind('/') {
                Some(i) => &p[..i + 1],
                None => "/",
            }
        })
        .unwrap_or("/");
    Some(format!("{scheme}://{host}{dir}{href}"))
}

// ---------------------------------------------------------------- 路径

fn root() -> PathBuf {
    // 巡检产物根：非仓库根 CWD 下跑会静默读空 sites.json 空转，
    // 部署侧用 LANGFIXER_PATROL_ROOT 钉死；run 遇空表拒跑兑底。
    match std::env::var("LANGFIXER_PATROL_ROOT") {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from("patrol"),
    }
}
fn sites_path() -> PathBuf {
    root().join("sites.json")
}
fn state_path(domain: &str) -> PathBuf {
    root().join("state").join(format!("{domain}.json"))
}
fn results_dir() -> PathBuf {
    root().join("results")
}
fn reports_dir() -> PathBuf {
    root().join("reports")
}

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1);
}
/// 同目录 temp+rename：原子落盘，进程被 kill 也不会留下半截 JSON。
fn write_atomic(path: &Path, data: &str) {
    let tmp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    if let Err(e) = fs::write(&tmp, data).and_then(|()| fs::rename(&tmp, path)) {
        die(&format!("写入 {} 失败：{e}", path.display()));
    }
}

fn load_sites() -> Vec<Site> {
    let p = sites_path();
    match fs::read_to_string(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => die(&format!("sites.json 读取失败：{e}")),
        // 解析失败必须拒跑：静默当空表会把巡检跑成零站点空报告还退 0。
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            die(&format!(
                "sites.json 解析失败：{e}——拒绝在坏表上运行，请先修复 {}",
                p.display()
            ))
        }),
    }
}
fn save_sites(sites: &[Site]) {
    fs::create_dir_all(root()).unwrap();
    write_atomic(
        &sites_path(),
        &(serde_json::to_string_pretty(sites).unwrap() + "\n"),
    );
}
fn load_state(domain: &str) -> SiteState {
    let p = state_path(domain);
    match fs::read_to_string(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SiteState::default(),
        Err(e) => die(&format!("state {} 读取失败：{e}", p.display())),
        // 半截/损坏的 state 若静默回退 default，该站历史会悄悄清零、
        // 下轮全部报「新增」且修复记录丢失，必须报错拒跑。
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            die(&format!(
                "state {} 解析失败：{e}——拒绝在坏 state 上运行，请先修复或显式删除该文件",
                p.display()
            ))
        }),
    }
}
fn save_state(domain: &str, st: &SiteState) {
    fs::create_dir_all(state_path(domain).parent().unwrap()).unwrap();
    write_atomic(
        &state_path(domain),
        &(serde_json::to_string(st).unwrap() + "\n"),
    );
}

fn load_lexicon() -> Lexicon {
    let dir = Path::new("lexicons");
    if dir.join("zh_gec_lexicon.json").exists() {
        Lexicon::load(dir)
    } else {
        Lexicon::default()
    }
}

// ---------------------------------------------------------------- 页面枚举

/// trs_index：每柱 `/{col}/index.html` + `/{col}/index_{p}.html` 分页，
/// 文章链接按 article_re 过滤；id_sweep：`url_template` 里替换 `{id}`。
fn enumerate_pages(site: &Site, ua: Option<&str>, quiet: bool) -> (Vec<String>, Vec<String>) {
    let say = |s: String| {
        if !quiet {
            println!("{s}");
        }
    };
    let mut urls: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let article_re = Regex::new(if site.article_re.is_empty() {
        r#"/p/\d+\.html$"#
    } else {
        &site.article_re
    })
    .expect("article_re 必须是合法正则");

    match site.shape.as_str() {
        "trs_index" => {
            let base = format!(
                "{}://{}",
                if site.scheme.is_empty() {
                    "https"
                } else {
                    &site.scheme
                },
                site.domain
            );
            let max_pages = if site.max_pages == 0 {
                MAX_LIST_PAGES_DEFAULT
            } else {
                site.max_pages
            };
            for col in &site.columns {
                let mut found_in_col = 0usize;
                let mut empties = 0usize;
                for p in 0..=max_pages {
                    let list_url = if p == 0 {
                        format!("{base}/{col}/index.html")
                    } else {
                        format!("{base}/{col}/index_{p}.html")
                    };
                    say(format!("[枚举] 柱 {col} 第 {p} 页 {list_url}"));
                    let (code, html) = match fetch_text(&list_url, ua) {
                        Ok((200, h)) => (200, h),
                        Ok((c, _)) => {
                            notes.push(format!("列表 {list_url} http {c}，柱 {col} 停于第 {p} 页"));
                            break;
                        }
                        Err(e) => {
                            notes.push(format!("列表 {list_url} {e}，柱 {col} 停于第 {p} 页"));
                            break;
                        }
                    };
                    let _ = code;
                    std::thread::sleep(FETCH_INTERVAL);
                    let mut new_here = 0usize;
                    for cap in Regex::new(r##"(?i)href=["']([^"']+)["']"##)
                        .unwrap()
                        .captures_iter(&html)
                    {
                        let Some(abs) = absolutize(&list_url, &cap[1]) else {
                            continue;
                        };
                        if !abs.starts_with(&format!(
                            "{}://{}",
                            if site.scheme.is_empty() {
                                "https"
                            } else {
                                &site.scheme
                            },
                            site.domain
                        )) {
                            continue; // 跳出本站
                        }
                        if abs.contains("/index") || !article_re.is_match(&abs) {
                            continue;
                        }
                        if seen.insert(abs.clone()) {
                            urls.push(abs);
                            new_here += 1;
                        }
                    }
                    found_in_col += new_here;
                    if new_here == 0 {
                        empties += 1;
                        if empties >= 3 {
                            break; // 连续三页无新链接即停（TRS 首页常与 index_1 重叠）
                        }
                    } else {
                        empties = 0;
                    }
                }
                notes.push(format!("柱 {col}：枚举 {found_in_col} 页"));
            }
        }
        "id_sweep" => {
            if site.id_range.len() != 2 || !site.url_template.contains("{id}") {
                notes.push("id_sweep 需要 url_template(含{{id}}) 与 id_range a,b".into());
                return (urls, notes);
            }
            for id in site.id_range[0]..=site.id_range[1] {
                // 护栏：id_range 配错可炸出百万 URL（trs_index 有 max_pages，这里也要有）
                let cap: usize = if site.max_pages > 0 {
                    site.max_pages
                } else {
                    2000
                };
                if urls.len() >= cap {
                    notes.push(format!("枚举达上限 {cap} 页截断（如需更多请调 max_pages）"));
                    break;
                }
                let u = site.url_template.replace("{id}", &id.to_string());
                if seen.insert(u.clone()) {
                    urls.push(u);
                }
            }
        }
        "link_seed" => {
            // 种子列表页（可带 query）抽一跳文章链；seed 自身匹配 article_re 时也算正文
            let seed_re = Regex::new(r#"^https?://[^/]+"#).unwrap();
            for seed in &site.seeds {
                say(format!("[枚举] 种子 {seed}"));
                let (code, html) = match fetch_text(seed, ua) {
                    Ok((200, h)) => (200, h),
                    Ok((c, _)) => {
                        notes.push(format!("列表 {seed} http {c} 跳过"));
                        continue;
                    }
                    Err(e) => {
                        notes.push(format!("列表 {seed} {e} 跳过"));
                        continue;
                    }
                };
                let _ = code;
                std::thread::sleep(FETCH_INTERVAL);
                let mut new_here = 0usize;
                if article_re.is_match(seed) && seen.insert(seed.clone()) {
                    urls.push(seed.clone());
                    new_here += 1;
                }
                for cap in Regex::new(r##"(?i)href=["']([^"']+)["']"##)
                    .unwrap()
                    .captures_iter(&html)
                {
                    let Some(abs) = absolutize(seed, &cap[1]) else {
                        continue;
                    };
                    // 同站（query 可不同）且形如正文
                    let Some(hostpart) = seed_re.find(seed).map(|m| m.as_str().to_string()) else {
                        continue;
                    };
                    if !abs.starts_with(&hostpart)
                        || abs.contains("/index")
                        || !article_re.is_match(&abs)
                    {
                        continue;
                    }
                    if seen.insert(abs.clone()) {
                        urls.push(abs);
                        new_here += 1;
                    }
                }
                notes.push(format!("种子 {seed}：抽 {new_here} 页"));
                say(format!("[枚举] 抽到 {new_here} 新链"));
            }
        }
        other => notes.push(format!("未知 shape: {other}")),
    }
    (urls, notes)
}

// ---------------------------------------------------------------- 巡检

fn run(
    only_domain: Option<&str>,
    ua: Option<&str>,
    allow_unauthorized: bool,
    quiet: bool,
    deep: bool,
) {
    let say = |s: String| {
        if !quiet {
            println!("{s}");
        }
    };
    // 深度模式 fail-fast：缺入口/凭证就拒跑整轮，别烧完一整轮逐页超时。
    let deep_ep = if deep {
        match detect_endpoint() {
            Ok(v) => Some(v),
            Err(e) => die(&format!("深度巡检无法开始：{e}")),
        }
    } else {
        None
    };
    let mode_now = if deep_ep.is_some() { "deep" } else { "quick" };
    let sites = load_sites();
    // article_re 预校验前置：若等站点循环里编译，后面的站写坏正则会 panic，
    // 而前面站点的 state 已落盘、results 最后才写，新 sig 会永远失踪。
    for site in &sites {
        if only_domain.is_some() && only_domain != Some(site.domain.as_str()) {
            continue;
        }
        let re = if site.article_re.is_empty() {
            r#"/p/\d+\.html$"#
        } else {
            &site.article_re
        };
        if let Err(e) = Regex::new(re) {
            die(&format!(
                "站点 {} 的 article_re 非法：{e}——先修 sites.json 再巡检",
                site.domain
            ));
        }
    }
    let _lock = match acquire_run_lock() {
        Some(f) => f,
        None => die("已有一轮巡检在跑（.run.lock 被占），等它结束后再试"),
    };
    let lexicon = load_lexicon();
    let run_id = now_run_id();
    fs::create_dir_all(results_dir()).unwrap();
    fs::create_dir_all(reports_dir()).unwrap();
    let results_path = results_dir().join(format!("{run_id}.jsonl"));
    let mut results: Vec<serde_json::Value> = Vec::new();
    let mut report = String::new();
    report.push_str(&format!("# 巡检报告 {run_id}\n\n"));

    if sites.is_empty() {
        die(&format!(
            "站点表为空：先用 add 登记，或检查工作目录/LANGFIXER_PATROL_ROOT（当前根={}）",
            root().display()
        ));
    }
    for site in &sites {
        if let Some(d) = only_domain {
            if site.domain != d {
                continue;
            }
        }
        if !site.authorized && !allow_unauthorized {
            report.push_str(&format!("## {} —— 跳过：未授权，不巡检\n\n", site.domain));
            continue;
        }
        let mut st = load_state(&site.domain);
        // 模式切换轮：快检与深度检出口径不同（深度多出 LLM 灰区 sig），
        // 本轮 sha 未变页也要用新模式重检一遍，且 sig 增减不判「已修复」；
        // 回归判定照常（同源 sig，不存在口径漂移）。
        let mode_switch = mode_switch_round(&st.mode, mode_now);
        say(format!(
            "[站点] {} shape={} 开始巡检",
            site.domain, site.shape
        ));
        let (urls, enum_notes) = enumerate_pages(site, ua, quiet);
        let mut body = String::new();
        body.push_str(&format!(
            "## {}\n\n- shape: {}  note: {}\n",
            site.domain, site.shape, site.note
        ));
        body.push_str(&format!(
            "- 检查模式：{}\n",
            if deep {
                "深度（服务端完整审校：规则→L3→决策→LLM 灰区复查；约数秒/页，费用主要来自灰区句 LLM 外呼）"
            } else {
                "快速（本地规则快筛）"
            }
        ));
        for n in &enum_notes {
            body.push_str(&format!("  - {n}\n"));
        }

        let prev_all: BTreeSet<String> = st
            .pages
            .values()
            .flat_map(|p| p.sigs.iter().cloned())
            .collect();
        let prev_urls: BTreeSet<String> = st.pages.keys().cloned().collect();

        let mut cur_pages: BTreeMap<String, PageState> = BTreeMap::new();
        let (mut n_fetch_ok, mut n_reuse, mut n_dead, mut n_err) = (0usize, 0usize, 0usize, 0usize);
        let mut new_sigs: Vec<(String, String)> = Vec::new(); // (url, sig)
        let mut regressions: Vec<(String, String)> = Vec::new();
        let mut dead_urls: Vec<String> = Vec::new();
        let mut err_urls: Vec<String> = Vec::new();

        let mut leftover_occ = 0usize;
        let n = urls.len();
        for (idx, url) in urls.iter().enumerate() {
            // scheme 自动降级：https 失败换 http（仅当 site.scheme 为空）
            let (code, html, final_url) = match fetch_text_ex(url, ua) {
                Ok(v) => v,
                Err(e) if !site.scheme.is_empty() || !url.starts_with("https://") => {
                    say(format!("[{}/{}] {} → 抓取失败({e})", idx + 1, n, url));
                    n_err += 1;
                    err_urls.push(url.clone());
                    std::thread::sleep(FETCH_INTERVAL); // 失败也要限速，死站不连击
                    continue;
                }
                Err(_) => {
                    let alt = url.replacen("https://", "http://", 1);
                    match fetch_text_ex(&alt, ua) {
                        Ok(v) => v,
                        Err(e) => {
                            say(format!(
                                "[{}/{}] {} → 抓取失败({e}，http降级亦败)",
                                idx + 1,
                                n,
                                url
                            ));
                            n_err += 1;
                            err_urls.push(url.clone());
                            std::thread::sleep(FETCH_INTERVAL);
                            continue;
                        }
                    }
                }
            };
            std::thread::sleep(FETCH_INTERVAL);
            if !host_in_site(url_host(&final_url).unwrap_or_default(), &site.domain) {
                say(format!(
                    "[{}/{}] {} → 重定向跳出本站({final_url})，跳过",
                    idx + 1,
                    n,
                    url
                ));
                n_err += 1;
                err_urls.push(format!("{url} → 跳出本站 {final_url}"));
                continue;
            }
            if code != 200 {
                say(format!("[{}/{}] {} → http {code} 跳过", idx + 1, n, url));
                n_err += 1;
                continue;
            }
            let sha = fnv64a(html.as_bytes());
            let cached = st.pages.get(url);
            let (sigs, hits) = if let Some(p) = cached
                && p.sha == sha
                && !mode_switch
            {
                say(format!(
                    "[{}/{}] {} → sha未变 复用 {}sig",
                    idx + 1,
                    n,
                    url,
                    p.sigs.len()
                ));
                n_reuse += 1;
                (p.sigs.clone(), Vec::new())
            } else {
                let text = html_to_text(&html);
                if is_dead(&text) {
                    say(format!(
                        "[{}/{}] {} → 死页签名({}字)",
                        idx + 1,
                        n,
                        url,
                        text.chars().count()
                    ));
                    n_dead += 1;
                    dead_urls.push(format!("{url} [死页签名] 文本{}字", text.chars().count()));
                    continue;
                }
                if text.chars().count() < MIN_BODY_CHARS {
                    say(format!(
                        "[{}/{}] {} → 壳页({}字)跳过",
                        idx + 1,
                        n,
                        url,
                        text.chars().count()
                    ));
                    n_dead += 1; // 壳页/纯导航，等同跳过
                    dead_urls.push(format!("{url} [壳页] 文本{}字", text.chars().count()));
                    continue;
                }
                let hits = match &deep_ep {
                    Some((d_url, d_token)) => match detect_deep(&text, d_url, d_token) {
                        Ok(h) => h,
                        Err(e) => {
                            say(format!("[{}/{}] {} → 深度检测失败({e})", idx + 1, n, url));
                            n_err += 1;
                            err_urls.push(format!("{url} [深度检测失败] {e}"));
                            continue;
                        }
                    },
                    None => detect_local(&text, &lexicon),
                };
                let sigs: Vec<String> = hits.iter().map(make_sig).collect();
                say(format!(
                    "[{}/{}] {} → {} {}字 {}sig",
                    idx + 1,
                    n,
                    url,
                    if deep { "深检" } else { "新筛" },
                    text.chars().count(),
                    sigs.len()
                ));
                n_fetch_ok += 1;
                (sigs, hits)
            };
            // 双口径对齐：迁移期 state 里可能仍存旧格式 sig（sha 未变页原样复用），
            // 新检出的命中同时按旧串比对，避免口径迁移轮把遗留误报成新增。
            let legacy_sigs: Vec<String> = hits.iter().map(make_sig_legacy).collect();
            for (i, sig) in sigs.iter().enumerate() {
                let seen = prev_all.contains(sig)
                    || legacy_sigs
                        .get(i)
                        .map(|l| prev_all.contains(l))
                        .unwrap_or(false);
                if seen {
                    leftover_occ += 1;
                }
                if !seen {
                    new_sigs.push((url.clone(), sig.clone()));
                    if let Some(hit) = hits.get(i) {
                        results.push(serde_json::json!({
                            "run": run_id, "domain": site.domain, "url": url, "sig": sig,
                            "type": hit.error_type, "rule_id": hit.rule_id,
                            "original": hit.original.chars().take(120).collect::<String>(),
                            "confidence": hit.confidence,
                        }));
                    }
                }
            }
            for (i, sig) in sigs.iter().enumerate() {
                let was_resolved = st.resolved.contains(sig)
                    || legacy_sigs
                        .get(i)
                        .map(|l| st.resolved.contains(l))
                        .unwrap_or(false);
                if was_resolved {
                    regressions.push((url.clone(), sig.clone()));
                }
            }
            cur_pages.insert(url.clone(), PageState { sha, sigs });
        }

        // 差分
        let mut resolved_sigs: Vec<String> = Vec::new();
        let mut dropped_pages: Vec<String> = Vec::new();
        let mut sig_migration_round = false;
        let cur_urls: BTreeSet<String> = cur_pages.keys().cloned().collect();
        for u in prev_urls.difference(&cur_urls) {
            dropped_pages.push(u.clone()); // 上轮有本轮无（改版/下线）：仅报告不动作
        }
        for u in prev_urls.intersection(&cur_urls) {
            let old: BTreeSet<String> = st.pages[u].sigs.iter().cloned().collect();
            let new: BTreeSet<String> = cur_pages[u].sigs.iter().cloned().collect();
            // 口径迁移别名：同 type|rule|归一60、仅多指纹段的旧串不算「已修复」，
            // 否则迁移轮会把全部旧 sig 误判已修复、下轮再误判回归。
            let new_alias: BTreeSet<String> = new
                .iter()
                .filter_map(|s| strip_fp(s).map(str::to_string))
                .collect();
            for s in old.difference(&new) {
                if new_alias.contains(s.as_str()) {
                    sig_migration_round = true;
                    continue;
                }
                if mode_switch {
                    // 模式切换轮跳判修复：sig 消失只是检出口径变了（LLM 灰区 sig
                    // 快检不产出），不是错误被修了；不跳会让深度轮 LLM sig 在快检轮
                    // 批量误判已修复、再下轮批量误判回归。
                    continue;
                }
                resolved_sigs.push(s.clone());
                st.resolved.insert(s.clone());
            }
        }
        for (u, s) in &regressions {
            // 双串一并出表：只删新串会让旧串永驻 resolved，之后每轮误报回归。
            st.resolved.remove(s);
            if let Some(l) = strip_fp(s) {
                st.resolved.remove(l);
            }
            let _ = u;
        }
        let leftover: usize = leftover_occ;
        if sig_migration_round {
            body.push_str(
                "注：本轮为 sig 口径迁移轮（双口径对齐），不应出现批量「已修复+新增」跳变；复核后此注不再出现。\n\n",
            );
        }
        if mode_switch {
            body.push_str(&format!(
                "注：本轮为检查模式切换轮（{}→{}）：未变页已用新模式重检；本轮 sig 差异不判「已修复」，新增与回归照常上报。下轮起恢复常规判定。\n\n",
                if st.mode == "deep" { "深度" } else { "快速" },
                if mode_now == "deep" { "深度" } else { "快速" }
            ));
        }

        body.push_str(&format!(
            "- 枚举 {} 页：新筛 {} / sha 复用 {} / 死页壳页 {} / 抓取失败 {}\n\
             - sig：新增 {} · 遗留 {} · 已修复 {} · 回归 {}\n\n",
            urls.len(),
            n_fetch_ok,
            n_reuse,
            n_dead,
            n_err,
            new_sigs.len(),
            leftover,
            resolved_sigs.len(),
            regressions.len(),
        ));
        if !new_sigs.is_empty() {
            body.push_str("### 新增样例（前 20）\n\n");
            for (u, s) in new_sigs.iter().take(20) {
                body.push_str(&format!("- `{s}`\n  <{u}>\n"));
            }
            body.push('\n');
        }
        if !dead_urls.is_empty() {
            body.push_str("### 死页/壳页（前 20）\n\n");
            for d in dead_urls.iter().take(20) {
                body.push_str(&format!("- {d}\n"));
            }
            body.push('\n');
        }
        if !err_urls.is_empty() {
            body.push_str(&format!("### 抓取失败（{} 页，前 20）\n\n", err_urls.len()));
            for u in err_urls.iter().take(20) {
                body.push_str(&format!("- {u}\n"));
            }
            body.push('\n');
        }
        if !regressions.is_empty() {
            body.push_str("### 回归\n\n");
            for (u, s) in regressions.iter().take(20) {
                body.push_str(&format!("- `{s}`\n  <{u}>\n"));
            }
            body.push('\n');
        }
        if !dropped_pages.is_empty() {
            body.push_str(&format!(
                "- 上轮有本轮无的页面：{}（改版/下线，未判修复）\n\n",
                dropped_pages.len()
            ));
        }

        st.pages = cur_pages;
        st.last_run = run_id.clone();
        st.mode = mode_now.to_string();
        save_state(&site.domain, &st);
        report.push_str(&body);
    }

    fs::write(
        &results_path,
        results
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            + if results.is_empty() { "" } else { "\n" },
    )
    .unwrap();
    let report_path = reports_dir().join(format!("{run_id}.md"));
    fs::write(&report_path, &report).unwrap();
    print!("{report}");
    println!(
        "报告: {}\n结果: {}",
        report_path.display(),
        results_path.display()
    );
}

// ---------------------------------------------------------------- report

fn report(only_domain: Option<&str>) {
    let sites = load_sites();
    for site in &sites {
        if let Some(d) = only_domain
            && site.domain != d
        {
            continue;
        }
        let st = load_state(&site.domain);
        let sigs: usize = st.pages.values().map(|p| p.sigs.len()).sum();
        let with_sig: usize = st.pages.values().filter(|p| !p.sigs.is_empty()).count();
        println!(
            "{}: 页面 {}（带 sig {}）· sig 合计 {} · 已修复待回归观察 {} · 上次巡检 {} · 模式 {}",
            site.domain,
            st.pages.len(),
            with_sig,
            sigs,
            st.resolved.len(),
            if st.last_run.is_empty() {
                "-"
            } else {
                &st.last_run
            },
            match st.mode.as_str() {
                "deep" => "深度",
                "quick" => "快速",
                _ => "-",
            }
        );
    }
    let mut reports: Vec<_> = fs::read_dir(reports_dir()).map_or_else(
        |_| vec![],
        |rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map_or(false, |x| x == "md"))
                .map(|e| e.path())
                .collect()
        },
    );
    reports.sort();
    if let Some(p) = reports.last() {
        println!("最近报告: {}", p.display());
    }
}

// ---------------------------------------------------------------- export

fn export(domain: &str, out: &Path, ua: Option<&str>) {
    let sites = load_sites();
    let Some(site) = sites.iter().find(|s| s.domain == domain) else {
        eprintln!("站点未登记: {domain}");
        std::process::exit(1);
    };
    if !site.authorized {
        eprintln!("拒绝导出：{domain} 未登记授权");
        std::process::exit(1);
    }
    let st = load_state(domain);
    fs::create_dir_all(out).unwrap();
    let mut lines: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    for url in st.pages.keys() {
        let (code, html, final_url) = match fetch_text_ex(url, ua) {
            Ok(v) => v,
            Err(_) if url.starts_with("https://") => {
                let alt = url.replacen("https://", "http://", 1);
                match fetch_text_ex(&alt, ua) {
                    Ok(v) => v,
                    Err(_) => {
                        skipped += 1;
                        std::thread::sleep(FETCH_INTERVAL);
                        continue;
                    }
                }
            }
            Err(_) => {
                skipped += 1;
                std::thread::sleep(FETCH_INTERVAL);
                continue;
            }
        };
        std::thread::sleep(FETCH_INTERVAL);
        if !host_in_site(url_host(&final_url).unwrap_or_default(), domain) {
            skipped += 1; // 重定向落点在站外：正文不是本站授权内容，不进语料
            continue;
        }
        if code != 200 {
            skipped += 1;
            continue;
        }
        let text = html_to_text(&html);
        if is_dead(&text) || text.chars().count() < MIN_BODY_CHARS {
            skipped += 1;
            continue;
        }
        lines.push(
            serde_json::json!({
                "url": url,
                "domain": domain,
                "title": page_title(&html),
                "text": text,
                "fetched_at": now_date(),
                "fetcher": "langfixer-export",
            })
            .to_string(),
        );
    }
    fs::write(
        out.join("pages.jsonl"),
        lines.join("\n") + if lines.is_empty() { "" } else { "\n" },
    )
    .unwrap();
    fs::write(
        out.join("meta.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "source": "langfixer-site-patrol",
            "fetcher": "langfixer-export",
            "domain": domain,
            "site_note": site.note,
            "exported_at": now_date(),
            "count": lines.len(),
            "skipped": skipped,
            "purpose": "盲测评测集原料（经 cec-corpus 门+脱敏后方可入库；非训练语料）",
        }))
        .unwrap()
            + "\n",
    )
    .unwrap();
    println!(
        "导出 {} 页 -> {}（跳过 {skipped}）",
        lines.len(),
        out.display()
    );
}

// ---------------------------------------------------------------- add

fn add(args: &HashMap<String, String>, flags: &BTreeSet<String>) {
    let domain = args.get("domain").cloned().unwrap_or_default();
    if domain.is_empty() {
        eprintln!("add 需要 --domain");
        std::process::exit(1);
    }
    let mut sites = load_sites();
    if sites.iter().any(|s| s.domain == domain) {
        eprintln!("站点已登记: {domain}");
        std::process::exit(1);
    }
    let id_range = args
        .get("id-range")
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<u64>().ok())
                .collect()
        })
        .unwrap_or_default();
    let site = Site {
        domain: domain.clone(),
        scheme: args.get("scheme").cloned().unwrap_or_default(),
        shape: args
            .get("shape")
            .cloned()
            .unwrap_or_else(|| "trs_index".into()),
        columns: args
            .get("columns")
            .map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
        article_re: args.get("article-re").cloned().unwrap_or_default(),
        url_template: args.get("url-template").cloned().unwrap_or_default(),
        seeds: args
            .get("seeds")
            .map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
        id_range,
        max_pages: args
            .get("max-pages")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        authorized: flags.contains("authorized"),
        note: args.get("note").cloned().unwrap_or_default(),
        added: now_date(),
    };
    sites.push(site);
    save_sites(&sites);
    println!(
        "已登记 {domain}（authorized={}）",
        flags.contains("authorized")
    );
}

// ---------------------------------------------------------------- probe

/// 把 URL 的 path+query 正则化：转义元字符，数字段→ \d+（scheme/域名剔除，
/// 便于 http/https 两侧都能命中）
fn regexify_path(url: &str) -> Option<String> {
    let i_host = url.find("://")? + 3;
    let i_path = url[i_host..].find('/')? + i_host;
    let path = &url[i_path..];
    if path.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut in_digits = false;
    for ch in path.chars() {
        if ch.is_ascii_digit() {
            if !in_digits {
                out.push_str(r"\d+");
                in_digits = true;
            }
        } else {
            in_digits = false;
            if ".^$*+?()[]{}|\\".contains(ch) {
                out.push('\\');
            }
            out.push(ch);
        }
    }
    Some(out)
}

/// 从样本 URL 集推导多数形正则（频次最高；并列取更短的）
fn majority_shape(urls: &[String]) -> Option<String> {
    let mut cnt: HashMap<String, usize> = HashMap::new();
    for u in urls.iter().take(20) {
        if let Some(s) = regexify_path(u) {
            *cnt.entry(s).or_default() += 1;
        }
    }
    cnt.into_iter()
        .max_by_key(|(s, n)| (*n, std::cmp::Reverse(s.len())))
        .map(|(s, _)| generalize_static(s))
}

/// 静态正文名（TRS 的 t日期_编号.html）与栏目无关：去掉多数派顺带抽到的栏目前缀，
/// 否则 article_re 只会命中采样到的那一两个栏目，其余栏目正文会被枚举过滤掉。
fn generalize_static(shape: String) -> String {
    if shape.ends_with(r"/t\d+_\d+\.html") {
        r"/t\d+_\d+\.html".to_string()
    } else {
        shape
    }
}

/// 抽同站链接（去重、保序；协议护栏由 absolutize 保证）
fn site_links(base: &str, html: &str) -> Vec<String> {
    let href_re = Regex::new(r##"(?i)href=["']([^"']+)["']"##).unwrap();
    let mut out: Vec<String> = Vec::new();
    for cap in href_re.captures_iter(html) {
        let Some(abs) = absolutize(base, &cap[1]) else {
            continue;
        };
        if !abs.starts_with(base) {
            continue;
        }
        let tail = &abs[base.len()..];
        if !(tail.is_empty()
            || tail.starts_with('/')
            || tail.starts_with('?')
            || tail.starts_with('#'))
        {
            continue; // 防 https://domain-evil.com 这类前缀误判
        }
        if !out.contains(&abs) {
            out.push(abs);
        }
    }
    out
}

/// 登记判形：首页抽链分类 → trs_index / link_seed 候选 + 正文正则，输出 JSON。
/// 只取首页（trs 判形必要时再取 1 个栏目页），属登记适配而非巡检监控；
/// 输出仅 url/统计元数据，不落正文。管理台登记未指定形态时后台调它。
fn probe(args: &HashMap<String, String>) {
    let domain = args.get("domain").cloned().unwrap_or_default();
    if domain.is_empty() {
        eprintln!("probe 需要 --domain");
        std::process::exit(1);
    }
    let ua = args.get("ua").map(|s| s.as_str());
    // scheme：https 通→自动（空）；仅 http 通→http；都死→探测失败
    let mut scheme = String::new();
    let mut html: Option<String> = None;
    for s in ["https", "http"] {
        match fetch_text(&format!("{s}://{domain}/"), ua) {
            Ok((c, h)) if (200..400).contains(&c) && !h.trim().is_empty() => {
                scheme = if s == "https" {
                    String::new()
                } else {
                    "http".into()
                };
                html = Some(h);
                break;
            }
            _ => std::thread::sleep(FETCH_INTERVAL),
        }
    }
    let Some(html) = html else {
        println!(
            "{}",
            serde_json::json!({"domain": domain, "error": "首页不可达（https/http 均失败）"})
        );
        std::process::exit(1);
    };
    let base = format!(
        "{}://{domain}",
        if scheme.is_empty() { "https" } else { &scheme }
    );
    let links = site_links(&base, &html);

    let trs_re = Regex::new(&format!(
        r#"^https?://{}/([A-Za-z0-9_-]+)/index(_\d+)?\.html"#,
        regex::escape(&domain)
    ))
    .unwrap();
    let id_re = Regex::new(r"(?i)[?&][a-z_]*(?:id|doi|guid)=\d+").unwrap();
    let static_re = Regex::new(
        r"/[A-Za-z0-9_./-]*\d{3,}[A-Za-z0-9_.-]*\.(?:html?|shtml|jhtml|php|aspx?|jsp)(?:$|[?#])",
    )
    .unwrap();

    let mut cols: BTreeSet<String> = BTreeSet::new();
    let mut n_index = 0usize;
    let mut static_hits: Vec<String> = Vec::new();
    let mut id_hits: Vec<String> = Vec::new();
    for u in &links {
        if let Some(c) = trs_re.captures(u) {
            n_index += 1;
            cols.insert(c[1].to_string());
            continue;
        }
        if id_re.is_match(u) {
            id_hits.push(u.clone());
        } else if static_re.is_match(u) {
            static_hits.push(u.clone());
        }
    }

    let shape: String;
    let mut columns: Vec<String> = Vec::new();
    let mut article_re = String::new();
    let mut notes: Vec<String> = Vec::new();
    if cols.len() >= 2 && n_index >= 4 {
        shape = "trs_index".into();
        columns = cols.into_iter().take(12).collect();
        if static_hits.len() >= 3 {
            // 首页已见正文形；trs 默认形够用则留空
            article_re = majority_shape(&static_hits).unwrap_or_default();
            if article_re == r"/p/\d+\.html" {
                article_re = String::new();
            }
        } else {
            // 首页只见列表链：再取首个栏目页判正文形
            std::thread::sleep(FETCH_INTERVAL);
            let col_url = format!("{base}/{}/index.html", columns[0]);
            match fetch_text(&col_url, ua) {
                Ok((200, h2)) => {
                    let hits: Vec<String> = site_links(&base, &h2)
                        .into_iter()
                        .filter(|u| {
                            !trs_re.is_match(u) && (static_re.is_match(u) || id_re.is_match(u))
                        })
                        .collect();
                    article_re = majority_shape(&hits).unwrap_or_default();
                    if article_re.is_empty() {
                        notes.push(format!(
                            "栏目页 {col_url} 未见稳定正文形，正文过滤依默认 /p/\\d+\\.html"
                        ));
                    }
                }
                _ => notes.push(format!(
                    "栏目页 {col_url} 不可达，正文过滤依默认 /p/\\d+\\.html"
                )),
            }
        }
    } else if id_hits.len() >= 5 {
        shape = "link_seed".into();
        article_re =
            majority_shape(&id_hits).unwrap_or_else(|| r"[?&][a-z_]*(?:id|doi|guid)=\d+".into());
        notes.push(format!("首页见 query-id 正文形 {} 条", id_hits.len()));
    } else if static_hits.len() >= 5 {
        shape = "link_seed".into();
        article_re = majority_shape(&static_hits).unwrap_or_default();
        notes.push(format!("首页见静态正文形 {} 条", static_hits.len()));
    } else {
        shape = "link_seed".into();
        notes.push(
            "未能判出正文形：登记为 link_seed + 首页种子，建议在面板「高级」补正文正则".into(),
        );
        // 站外正文诊断：同站链判不出形时，看正文是否托管在别的域名。
        // 只统计首页已抓 HTML 里的链接，不再发起任何抓取。
        let host_re = Regex::new(r"(?i)^https?://([^/]+)").unwrap();
        let href_re = Regex::new(r##"(?i)href=["']([^"']+)["']"##).unwrap();
        let mut offsite: BTreeMap<String, usize> = BTreeMap::new();
        for cap in href_re.captures_iter(&html) {
            let Some(abs) = absolutize(&base, &cap[1]) else {
                continue;
            };
            if abs.starts_with(&base) || abs.contains("/index") {
                continue;
            }
            if !(static_re.is_match(&abs) || id_re.is_match(&abs)) {
                continue;
            }
            let Some(h) = host_re.captures(&abs) else {
                continue;
            };
            *offsite.entry(h[1].to_string()).or_default() += 1;
        }
        if let Some((host, n)) = offsite.into_iter().max_by_key(|(_h, n)| *n) {
            if n >= 5 {
                notes.push(format!(
                    "首页的 {n} 条正文形链接指向站外域名 {host}：本站正文疑托管于 {host}，建议改登记 {host} 并在「高级」补正文正则"
                ));
            }
        }
    }
    println!(
        "{}",
        serde_json::json!({
            "domain": domain,
            "scheme": scheme,
            "shape": shape,
            "columns": columns,
            "article_re": article_re,
            "url_template": "",
            "id_range": [],
            "max_pages": 0,
            "seeds": [format!("{base}/")],
            "notes": notes,
        })
    );
}

// ---------------------------------------------------------------- main

fn parse_args(argv: &[String]) -> (String, HashMap<String, String>, BTreeSet<String>) {
    let mut cmd = String::new();
    let mut args = HashMap::new();
    let mut flags = BTreeSet::new();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if a.starts_with("--") {
            let key = a[2..].to_string();
            if i + 1 < argv.len() && !argv[i + 1].starts_with("--") {
                args.insert(key, argv[i + 1].clone());
                i += 2;
                continue;
            }
            flags.insert(key);
        } else if cmd.is_empty() {
            cmd = a.clone();
        }
        i += 1;
    }
    (cmd, args, flags)
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, args, flags) = parse_args(&argv);
    match cmd.as_str() {
        "add" => add(&args, &flags),
        "run" => run(
            args.get("domain").map(|s| s.as_str()),
            args.get("ua").map(|s| s.as_str()),
            flags.contains("allow-unauthorized"),
            flags.contains("quiet"),
            flags.contains("deep"),
        ),
        "report" => report(args.get("domain").map(|s| s.as_str())),
        "export" => {
            let Some(domain) = args.get("domain") else {
                eprintln!("export 需要 --domain");
                std::process::exit(1);
            };
            let Some(out) = args.get("out") else {
                eprintln!("export 需要 --out PATH");
                std::process::exit(1);
            };
            export(domain, Path::new(out), args.get("ua").map(|s| s.as_str()));
        }
        "page" => {
            let Some(url) = args.get("url") else {
                eprintln!("page 需要 --url");
                std::process::exit(1)
            };
            let json_out = flags.contains("json");
            match fetch_text(url, args.get("ua").map(|s| s.as_str())) {
                Ok((code, html)) => {
                    let text = html_to_text(&html);
                    let dead = is_dead(&text);
                    let hits = detect_local(&text, &load_lexicon());
                    if json_out {
                        // 管理台「处理建议」用：逐条原文→建议（正文不落盘）
                        let issues: Vec<serde_json::Value> =
                            hits.iter().map(|h| issue_json(&text, h)).collect();
                        println!(
                            "{}",
                            serde_json::json!({
                                "url": url,
                                "http": code,
                                "chars": text.chars().count(),
                                "dead": dead,
                                "issues": issues,
                            })
                        );
                    } else {
                        println!(
                            "http {code} 字节 {} 文本 {} 字 dead={dead}",
                            html.len(),
                            text.chars().count()
                        );
                        println!("预览: {}", text.chars().take(160).collect::<String>());
                        println!("sig 数: {}", hits.len());
                    }
                }
                Err(e) => {
                    if json_out {
                        println!("{}", serde_json::json!({ "url": url, "error": e }));
                    } else {
                        println!("抓取失败: {e}");
                    }
                }
            }
        }
        "probe" => probe(&args),
        "" => eprintln!("用法: site-patrol add|run|report|export|probe [--domain D ...]"),
        other => eprintln!("未知命令: {other}（add|run|report|export|probe）"),
    }
}

// ---------------------------------------------------------------- 单测（纯函数，不碰网络）

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_url_derivation() {
        let env = |pairs: &[(&str, &str)]| {
            let m: std::collections::HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            move |k: &str| m.get(k).cloned()
        };
        // 显式入口最优先
        assert_eq!(
            detect_url_from(env(&[
                ("GEC_PATROL_DETECT_URL", "http://10.0.0.9:9999/gec/detect"),
                ("LANGFIXER_BIND", "172.18.0.1:4801"),
            ])),
            "http://10.0.0.9:9999/gec/detect"
        );
        // 生产绑定地址直拼（容器网 IP:port）
        assert_eq!(
            detect_url_from(env(&[("LANGFIXER_BIND", "172.18.0.1:4801")])),
            "http://172.18.0.1:4801/gec/detect"
        );
        // 通配绑定不可直连 → 回环化保留端口
        assert_eq!(
            detect_url_from(env(&[("LANGFIXER_BIND", "0.0.0.0:4900")])),
            "http://127.0.0.1:4900/gec/detect"
        );
        // dev 缺省：回环 + PORT（缺 4801）
        assert_eq!(
            detect_url_from(env(&[])),
            "http://127.0.0.1:4801/gec/detect"
        );
        assert_eq!(
            detect_url_from(env(&[("PORT", "5000")])),
            "http://127.0.0.1:5000/gec/detect"
        );
    }

    #[test]
    fn deep_request_pins_level_two() {
        // 缺省 level=1 时 L3/③-T 门控（level≥2）都不参与，一次 LLM 都不调，
        // 「深度检查」名不副实——请求体必须显式钉 level=2
        let v = deep_request("测试正文");
        assert_eq!(v["level"], serde_json::json!(2));
        assert_eq!(v["lang"], "zh");
        assert_eq!(v["text"], "测试正文");
    }

    #[test]
    fn mode_switch_round_semantics() {
        // 首轮（state 无 mode，含老 state 的 ""）：空串按 quick 参与判定——
        // 切快检不算切换，切深度算（老 state 账本里挂的是快检 sig，必须重检）
        assert!(!mode_switch_round("", "quick"));
        assert!(mode_switch_round("", "deep"));
        // 同模式连续轮不算切换（照常判修复）
        assert!(!mode_switch_round("quick", "quick"));
        assert!(!mode_switch_round("deep", "deep"));
        // 双向切换都算：深度→快检是误判修复的主雷区，快检→深度重检一遍也要跳
        assert!(mode_switch_round("deep", "quick"));
        assert!(mode_switch_round("quick", "deep"));
    }

    #[test]
    fn state_mode_field_backward_compatible() {
        // 存量 state（无 mode 字段）必须照常解析，mode 落空串 = 按快检参与切换判定
        let st: SiteState =
            serde_json::from_str(r#"{"pages":{},"resolved":[],"last_run":"20260101-010101"}"#)
                .unwrap();
        assert_eq!(st.mode, "");
        assert!(!mode_switch_round(&st.mode, "quick"));
        assert!(mode_switch_round(&st.mode, "deep"));
        // 深度账本后的快检轮 → 必须判为切换轮
        let deep: SiteState =
            serde_json::from_str(r#"{"pages":{},"resolved":[],"last_run":"x","mode":"deep"}"#)
                .unwrap();
        assert!(mode_switch_round(&deep.mode, "quick"));
    }

    #[test]
    fn fnv_stable_and_distinct() {
        assert_eq!(fnv64a(b"abc"), fnv64a(b"abc"));
        assert_ne!(fnv64a(b"abc"), fnv64a(b"abd"));
    }

    #[test]
    fn absolutize_paths() {
        assert_eq!(
            absolutize("https://a.cn/x/y.html", "/z").as_deref(),
            Some("https://a.cn/z")
        );
        assert_eq!(
            absolutize("https://a.cn/x/y.html", "//b.cn/z").as_deref(),
            Some("https://b.cn/z")
        );
        assert_eq!(
            absolutize("https://a.cn/x/y.html", "w.html").as_deref(),
            Some("https://a.cn/x/w.html")
        );
        assert!(absolutize("https://a.cn/x/y.html", "#frag").is_none());
        assert!(absolutize("https://a.cn/x/y.html", "javascript:void(0)").is_none());
    }

    #[test]
    fn entities_named_and_numeric() {
        assert_eq!(decode_entities("A&amp;B &#38169;&#38169;"), "A&B 错错");
        assert_eq!(decode_entities("x&y"), "x&y");
        assert_eq!(decode_entities("&ldquo;quote&rdquo;"), "“quote”");
    }

    #[test]
    fn regexify_collapses_digits() {
        assert_eq!(
            regexify_path("https://a.cn/p/123.html").as_deref(),
            Some(r"/p/\d+\.html")
        );
        assert_eq!(regexify_path("https://a.cn"), None);
    }

    #[test]
    fn host_membership_no_trick() {
        assert!(host_in_site("www.a.cn", "a.cn"));
        assert!(host_in_site("a.cn", "a.cn"));
        assert!(!host_in_site("evil-a.cn", "a.cn"));
        assert!(!host_in_site("a.cn.evil.com", "a.cn"));
        assert_eq!(url_host("http://d.x.cn/a?b=1#c").as_deref(), Some("d.x.cn"));
    }

    #[test]
    fn decode_body_utf8_gbk_gb18030() {
        assert_eq!(decode_body("纠错".as_bytes()).as_deref(), Some("纠错"));
        assert_eq!(
            decode_body(b"<html>ok</html>").as_deref(),
            Some("<html>ok</html>")
        );
        // 无声明的 GBK 字节：嗅探落到 windows-1252 时必须走 GB18030 兑底
        let (gbk, _, _) = encoding_rs::GBK.encode("中文纠错测试");
        assert_eq!(decode_body(&gbk).as_deref(), Some("中文纠错测试"));
    }

    #[test]
    fn context_of_char_boundary_safe() {
        let text = "公司最近的经营情况，数据不错。";
        let span = ["公司最近的".len(), "公司最近的经营".len()];
        let c = context_of(text, span);
        assert!(c.contains("经营"));
    }

    fn err(t: &str, rule: Option<&str>, original: &str) -> GecError {
        GecError {
            lang: "zh".into(),
            error_type: t.into(),
            confidence: 0.9,
            span: [0, original.len()],
            original: original.into(),
            correction: None,
            message: String::new(),
            category: None,
            rule_id: rule.map(str::to_string),
            suggestions: Vec::new(),
            issue_type: None,
            source: None,
            also_found_by: Vec::new(),
        }
    }

    #[test]
    fn sig_fingerprint_breaks_prefix_collision() {
        // 共享 60 字前缀、后缀不同的两条错误：旧口径同串（漏报），新口径靠指纹分开
        let prefix: String = "的".repeat(60);
        let a = err("zi", Some("z001"), &format!("{prefix}甲"));
        let b = err("zi", Some("z001"), &format!("{prefix}乙"));
        assert_eq!(make_sig_legacy(&a), make_sig_legacy(&b));
        assert_ne!(make_sig(&a), make_sig(&b));
        // 迁移别名依赖这个恒等式：新串去掉指纹段 == 旧串
        assert_eq!(strip_fp(&make_sig(&a)), Some(make_sig_legacy(&a).as_str()));
    }

    #[test]
    fn sig_whitespace_insensitive() {
        let a = err("zi", Some("z1"), "经营  状况\n良好");
        let b = err("zi", Some("z1"), "经营 状况 良好");
        assert_eq!(make_sig(&a), make_sig(&b));
    }

    #[test]
    fn fingerprint_helpers() {
        let s = sig_new("zi", Some("z1"), "测试文本");
        assert!(has_fp(&s));
        assert_eq!(
            strip_fp(&s),
            Some(sig_legacy("zi", Some("z1"), "测试文本").as_str())
        );
        assert!(!has_fp("zi|z1|纯旧串"));
        assert_eq!(strip_fp("zi|z1|纯旧串"), None);
    }

    #[test]
    fn dead_404_strict_no_false_positive() {
        assert!(!is_dead("404 页报告")); // 正文里単独提到 404，不是死页
        assert!(is_dead("404 Not Found"));
        assert!(is_dead("错误码：404"));
        assert!(is_dead("您访问的页面不存在"));
        // 长正文里提到 404 不判死页（长度闸）
        let long = format!("{}本文介绍 404 页面设计原则。", "纠".repeat(400));
        assert!(!is_dead(&long));
    }
}
