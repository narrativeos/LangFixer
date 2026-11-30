//! 响应兼容层：把各家 REST 响应归一为 [`ExternalIssue`]。
//!
//! 兼容层只描述**响应侧**的字段差异（问题数组路径、字段名、span 单位），
//! 由身份模板给出缺省、端点级可覆盖（N02 表单）；未定型的厂商协议
//! 按此模板在 N03 实调期校准，字段结构不动。
//!
//! span 坐标系铁律：归一结果一律为**原文的字节偏移**，与 LangFixer
//! 内部 Error 对齐；字符偏移经原文 char→byte 换算，句对模式经字级 diff 展开。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::diff::char_diff_edits;
use crate::types::{ExternalIssue, ProviderError};

/// span 单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpanUnit {
    /// 字节偏移（缺省）
    #[default]
    Bytes,
    /// 字符偏移（按原文换算为字节）
    Chars,
    /// 无位置信息，按「原句 + 纠正句」做字级 diff 定位
    SentenceDiff,
}

/// 兼容层：响应字段映射描述。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompatLayer {
    /// 问题数组在响应 JSON 中的点路径（如 `data.results`；空 = 顶层即数组）
    #[serde(default)]
    pub issues_path: String,
    /// 原文片段时间字段（缺 `src`；SentenceDiff 下可空，按 span 切片回填）
    #[serde(default = "default_src_field")]
    pub src_field: String,
    /// 建议替换字段（缺 `ref`；部分厂商叫 `suggest`/`correction`）
    #[serde(default = "default_ref_field")]
    pub ref_field: String,
    /// 类型码字段（缺 `type`）
    #[serde(default = "default_type_field")]
    pub type_field: String,
    /// span 数组字段（`[start, end]`；与 start/len 二选一）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span_field: Option<String>,
    /// 起点字段（配 len_field）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_field: Option<String>,
    /// 长度字段
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len_field: Option<String>,
    /// span 单位
    #[serde(default)]
    pub span_unit: SpanUnit,
    /// 原句字段（SentenceDiff 用）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_field: Option<String>,
    /// 纠正句字段（SentenceDiff 用）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected_field: Option<String>,
}

fn default_src_field() -> String {
    "src".into()
}
fn default_ref_field() -> String {
    "ref".into()
}
fn default_type_field() -> String {
    "type".into()
}

impl CompatLayer {
    /// 通用 custom REST 缺省模板：顶层 `issues` 数组、字节 span `[start, end]`、
    /// 类型码直接透传 LangFixer 分类法字符串（直通即命中映射）。
    pub fn custom_default() -> Self {
        Self {
            issues_path: "issues".into(),
            src_field: default_src_field(),
            ref_field: default_ref_field(),
            type_field: default_type_field(),
            span_field: Some("span".into()),
            start_field: None,
            len_field: None,
            span_unit: SpanUnit::Bytes,
            original_field: None,
            corrected_field: None,
        }
    }

    // 注：蜜度已改用专用 adapter（[`crate::midu::MiduAdapter`]）——它的 checklist 项
    // 带嵌套 `type.belongId` / `action.id` / `suggest[]` 与 UTF-16 定位，不是本层
    // 能描述的「字段重命名 + span 单位」差异，故不保留蜜度模板。

    /// 方正模板（草稿）：`data.errors` 数组，句对（原句 + 纠正句）diff 定位。
    /// 同样以 N03 实调为准。
    pub fn fangzheng() -> Self {
        Self {
            issues_path: "data.errors".into(),
            src_field: "src".into(),
            ref_field: "ref".into(),
            type_field: "type".into(),
            span_field: None,
            start_field: None,
            len_field: None,
            span_unit: SpanUnit::SentenceDiff,
            original_field: Some("original".into()),
            corrected_field: Some("corrected".into()),
        }
    }
}

/// 点路径取值（空路径 = 原值；段名按对象键逐层下钻）。
pub fn dig<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(v);
    }
    let mut cur = v;
    for seg in path.split('.') {
        cur = cur.get(seg)?;
    }
    Some(cur)
}

fn field_str(obj: &serde_json::Map<String, Value>, key: &str) -> String {
    match obj.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn as_usize(v: &Value) -> Option<usize> {
    v.as_u64().map(|n| n as usize)
}

/// 原文的字符偏移 → 字节偏移表。
fn char_to_byte_map(text: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(text.chars().count() + 1);
    let mut byte = 0;
    for c in text.chars() {
        map.push(byte);
        byte += c.len_utf8();
    }
    map.push(byte);
    map
}

/// 按兼容层从响应体提取归一问题列表。`original` 是本次送校的原文
/// （span 切片与字符换算都以它为准；provider 回显的 src 不信任）。
pub fn extract_issues(
    compat: &CompatLayer,
    body: &Value,
    original: &str,
) -> Result<Vec<ExternalIssue>, ProviderError> {
    let node = dig(body, &compat.issues_path).ok_or_else(|| {
        ProviderError::Malformed(format!("响应中找不到问题数组路径 {:?}", compat.issues_path))
    })?;
    let arr = node
        .as_array()
        .or_else(|| node.get("issue").and_then(|v| v.as_array()))
        .ok_or_else(|| ProviderError::Malformed("问题节点不是数组".into()))?;
    let c2b = matches!(compat.span_unit, SpanUnit::Chars).then(|| char_to_byte_map(original));
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| ProviderError::Malformed("问题项不是对象".into()))?;
        let raw_type = field_str(obj, &compat.type_field);
        let reference = field_str(obj, &compat.ref_field);
        let span: (usize, usize) = match compat.span_unit {
            SpanUnit::SentenceDiff => {
                let sentence = compat
                    .original_field
                    .as_ref()
                    .map(|f| field_str(obj, f))
                    .unwrap_or_default();
                let corrected = compat
                    .corrected_field
                    .as_ref()
                    .map(|f| field_str(obj, f))
                    .unwrap_or_default();
                let base = if sentence.is_empty() {
                    0
                } else {
                    original.find(&sentence).ok_or_else(|| {
                        ProviderError::Malformed("句对模式的原句不在送校文本中".into())
                    })?
                };
                // 句内 diff → 全局字节偏移；一条句对可展开多条问题
                let edits = char_diff_edits(&sentence, &corrected);
                if edits.is_empty() {
                    continue;
                }
                for (s, e, corr) in edits {
                    let (gs, ge) = (base + s, base + e);
                    out.push(ExternalIssue {
                        span: [gs, ge.min(original.len())],
                        src: original[gs..ge.min(original.len())].to_string(),
                        reference: corr,
                        type_code: raw_type.clone(),
                        error_type: None,
                    });
                }
                continue;
            }
            _ => {
                let (s, e) = if let Some(f) = &compat.span_field {
                    let pair = obj
                        .get(f)
                        .and_then(|v| v.as_array())
                        .ok_or_else(|| ProviderError::Malformed("span 字段不是数组".into()))?;
                    if pair.len() != 2 {
                        return Err(ProviderError::Malformed("span 字段长度应为 2".into()));
                    }
                    let (a, b) = (as_usize(&pair[0]), as_usize(&pair[1]));
                    (
                        a.ok_or_else(|| ProviderError::Malformed("span 起点非整数".into()))?,
                        b.ok_or_else(|| ProviderError::Malformed("span 终点非整数".into()))?,
                    )
                } else {
                    let start = compat
                        .start_field
                        .as_ref()
                        .and_then(|f| obj.get(f))
                        .and_then(as_usize)
                        .ok_or_else(|| ProviderError::Malformed("缺少 start 字段".into()))?;
                    let len = compat
                        .len_field
                        .as_ref()
                        .and_then(|f| obj.get(f))
                        .and_then(as_usize)
                        .unwrap_or(0);
                    (start, start + len)
                };
                match &c2b {
                    Some(map) => {
                        let bs = *map.get(s).unwrap_or(map.last().unwrap());
                        let be = *map.get(e.max(s)).unwrap_or(map.last().unwrap());
                        (bs, be.max(bs))
                    }
                    None => (s, e.max(s)),
                }
            }
        };
        let (s, e) = (span.0.min(original.len()), span.1.min(original.len()));
        let e = e.max(s);
        out.push(ExternalIssue {
            span: [s, e],
            src: original[s..e].to_string(),
            reference,
            type_code: raw_type,
            error_type: None,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dig_path() {
        let v = serde_json::json!({"data": {"results": [1, 2]}});
        assert_eq!(
            dig(&v, "data.results").unwrap().as_array().unwrap().len(),
            2
        );
        assert!(dig(&v, "data.missing").is_none());
        assert_eq!(dig(&v, "").unwrap(), &v);
    }

    #[test]
    fn span_array_bytes() {
        let compat = CompatLayer::custom_default();
        let body = serde_json::json!({"issues": [
            {"span": [3, 6], "src": "己", "ref": "已", "type": "spelling"}
        ]});
        let issues = extract_issues(&compat, &body, "他己经走了").unwrap();
        assert_eq!(issues[0].span, [3, 6]);
        assert_eq!(issues[0].src, "己");
        assert_eq!(issues[0].reference, "已");
        assert_eq!(issues[0].type_code, "spelling");
    }

    /// 字符 offset + length 形态的兼容层（供下游厂商/测试内联使用）
    fn char_offset_layer(path: &str) -> CompatLayer {
        CompatLayer {
            issues_path: path.into(),
            src_field: "src".into(),
            ref_field: "ref".into(),
            type_field: "type".into(),
            span_field: None,
            start_field: Some("start".into()),
            len_field: Some("length".into()),
            span_unit: SpanUnit::Chars,
            original_field: None,
            corrected_field: None,
        }
    }

    #[test]
    fn char_span_converts_to_bytes() {
        let compat = char_offset_layer("data.results");
        // 字符 offset + length 形态：按原文换算字节
        let body = serde_json::json!({"data": {"results": [
            {"start": 1, "length": 2, "src": "以经", "ref": "已经", "type": "101"}
        ]}});
        let issues = extract_issues(&compat, &body, "他以经走了").unwrap();
        // 字符 [1,3)「以经」→ 字节 [3,9)
        assert_eq!(issues[0].span, [3, 9]);
        assert_eq!(issues[0].src, "以经");
    }

    #[test]
    fn sentence_diff_expands_edits() {
        let compat = CompatLayer::fangzheng();
        // 原句在全文字节 [6, 15)（"他己经走了。" 起于第 2 字符）
        let body = serde_json::json!({"data": {"errors": [
            {"original": "他己经走了。", "corrected": "他已经走了。", "type": "typo"}
        ]}});
        let issues = extract_issues(&compat, &body, "上午他己经走了。").unwrap();
        assert_eq!(issues.len(), 1);
        // 句内 diff：己→已 句内字节 [3,6)；全文偏移 base(6)+3=9 起
        assert_eq!(issues[0].src, "己");
        assert_eq!(issues[0].reference, "已");
        assert_eq!(issues[0].span, [9, 12]);
        assert_eq!(issues[0].type_code, "typo");
    }

    #[test]
    fn malformed_when_path_missing() {
        let compat = char_offset_layer("data.results");
        let body = serde_json::json!({"code": 0});
        assert!(matches!(
            extract_issues(&compat, &body, "文本"),
            Err(ProviderError::Malformed(_))
        ));
    }

    #[test]
    fn clamps_out_of_range_spans() {
        let compat = CompatLayer::custom_default();
        let body = serde_json::json!({"issues": [
            {"span": [0, 9999], "src": "x", "ref": "y", "type": "t"}
        ]});
        let issues = extract_issues(&compat, &body, "你好").unwrap();
        assert_eq!(issues[0].span, [0, 6]);
    }
}
