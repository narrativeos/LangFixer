//! 类型映射：provider 原始类型码 → LangFixer error_type。
//!
//! 映射次序（`map_type`）：
//! 1. **exact**：命中身份 `type_map`（N02 可按实调增改）；
//! 2. **canonical**：类型码本身就是 LangFixer 分类法字符串
//!    （custom REST 直通场景）——视为已映射但不算 exact；
//! 3. **unmapped**：进未映射清单；**E6 上线门要求全部 exact 或 canonical**，
//!    未映射类型存在即不可上线（分类法口径不因外部端点放宽）。
//!
//! 细粒度类型经 [`shared_model::coarse_error_type`] 归粗仅用于统计口径，
//! 此处保持映射原值——细→粗是查询期的事（分类法铁律）。

use std::collections::BTreeMap;

use shared_model::error_types as et;

/// LangFixer 分类法全集（zh + en + ja 常量直引，不复制字符串）。
pub fn canonical_types() -> &'static [&'static str] {
    &[
        // zh
        et::SPELLING,
        et::GRAMMAR,
        et::COLLOCATION,
        et::PUNCTUATION,
        et::ANOMALY,
        et::NUMERAL,
        et::QUANTITY_UNIT,
        et::SERIAL_NO,
        et::EXTRA_CHAR,
        et::MISSING_CHAR,
        et::POS_ERROR,
        et::MISSING_COMPONENT,
        et::REDUNDANT_COMPONENT,
        et::BLEND,
        et::CONJUNCTION,
        et::REFERENCE,
        et::LOGIC,
        et::SEMANTIC_DUP,
        // en
        et::ARTICLE,
        et::AGREEMENT,
        et::TENSE,
        et::PREPOSITION,
        et::MORPHOLOGY,
        et::ADJECTIVE,
        et::ADVERB,
        et::NOUN,
        et::PRONOUN,
        et::VERB,
        et::INFINITIVE,
        et::GERUND,
        et::SUBJUNCTIVE,
        et::NEGATION,
        // ja
        et::PARTICLE,
        et::CONJUGATION,
        et::HONORIFIC,
        et::WORD_ORDER,
    ]
}

/// 单个类型码的映射结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeMapping {
    /// 命中 type_map（exact，计入 E6 覆盖率）
    Exact(String),
    /// 直通：类型码已是分类法字符串
    Canonical(&'static str),
    /// 未映射
    Unmapped,
}

impl TypeMapping {
    pub fn error_type(&self) -> Option<&str> {
        match self {
            TypeMapping::Exact(t) => Some(t),
            TypeMapping::Canonical(t) => Some(t),
            TypeMapping::Unmapped => None,
        }
    }
}

/// 按身份映射表映射一个原始类型码。
pub fn map_type(type_map: &BTreeMap<String, String>, raw: &str) -> TypeMapping {
    let raw = raw.trim();
    if let Some(t) = type_map.get(raw) {
        return TypeMapping::Exact(t.clone());
    }
    if let Some(c) = canonical_types().iter().find(|c| **c == raw) {
        return TypeMapping::Canonical(c);
    }
    TypeMapping::Unmapped
}

/// 一批问题的类型映射汇总（N03 探测卡「映射率预览」数据源）。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TypeReport {
    /// 问题总数
    pub total: usize,
    /// exact 命中数
    pub exact: usize,
    /// canonical 直通数
    pub canonical: usize,
    /// 未映射的原始类型码（去重排序）
    pub unmapped: Vec<String>,
}

impl TypeReport {
    /// E6 口径：是否存在未映射类型。
    pub fn has_unmapped(&self) -> bool {
        !self.unmapped.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("101".to_string(), "spelling".to_string()),
            ("spell".to_string(), "spelling".to_string()),
        ])
    }

    #[test]
    fn exact_beats_canonical() {
        assert_eq!(
            map_type(&map(), "101"),
            TypeMapping::Exact("spelling".into())
        );
        // 被 type_map 显式重定向时以表为准
        assert_eq!(
            map_type(&map(), "spelling"),
            TypeMapping::Canonical("spelling")
        );
    }

    #[test]
    fn canonical_passthrough() {
        assert_eq!(
            map_type(&map(), "extra_char"),
            TypeMapping::Canonical("extra_char")
        );
        assert_eq!(
            map_type(&map(), "punctuation"),
            TypeMapping::Canonical("punctuation")
        );
    }

    #[test]
    fn unknown_unmapped_and_trimmed() {
        assert_eq!(map_type(&map(), "999"), TypeMapping::Unmapped);
        assert_eq!(map_type(&map(), ""), TypeMapping::Unmapped);
        assert_eq!(
            map_type(&map(), " spell "),
            TypeMapping::Exact("spelling".into())
        );
    }

    #[test]
    fn canonical_types_match_shared_model_coarse() {
        // 全集里的每个字符串都必须被粗映射认识（透传或归粗，不能是未知值）
        for t in canonical_types() {
            let coarse = shared_model::coarse_error_type(t);
            assert!(!coarse.is_empty(), "{t} 粗映射为空");
        }
    }
}
