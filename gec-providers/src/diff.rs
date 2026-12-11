//! 字级 diff（LCS 匹配块间隙即编辑），产出**字节**偏移。
//!
//! 与 gec-core `llm.rs` 的 `char_diff_edits` 同算法（独立实现避免依赖检测内核）：
//! 句对模式（方正类响应）用它把「原句 → 纠正句」展开为带位置的编辑。

/// 返回编辑列表 `(orig_start, orig_end, corrected)`，偏移为**字节**。
pub fn char_diff_edits(original: &str, corrected: &str) -> Vec<(usize, usize, String)> {
    let a: Vec<char> = original.chars().collect();
    let b: Vec<char> = corrected.chars().collect();
    let n = a.len();
    let m = b.len();
    if original == corrected {
        return Vec::new();
    }
    let mut byte_a = vec![0usize; n + 1];
    for (k, c) in a.iter().enumerate() {
        byte_a[k + 1] = byte_a[k] + c.len_utf8();
    }
    let mut byte_b = vec![0usize; m + 1];
    for (k, c) in b.iter().enumerate() {
        byte_b[k + 1] = byte_b[k] + c.len_utf8();
    }
    // 后缀 LCS 动态规划
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    // 回溯收集匹配块（连续匹配合并为一块）
    let mut blocks: Vec<(usize, usize, usize)> = Vec::new();
    let mut i = 0;
    let mut j = 0;
    let mut start: Option<(usize, usize)> = None;
    let mut size = 0;
    while i < n && j < m {
        if a[i] == b[j] && dp[i][j] == dp[i + 1][j + 1] + 1 {
            if start.is_none() {
                start = Some((i, j));
            }
            size += 1;
            i += 1;
            j += 1;
        } else {
            if let Some((si, sj)) = start {
                blocks.push((si, sj, size));
                start = None;
                size = 0;
            }
            if dp[i + 1][j] >= dp[i][j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    if let Some((si, sj)) = start {
        blocks.push((si, sj, size));
    }
    // 匹配块之间的间隙 → 编辑
    let mut edits = Vec::new();
    let mut prev_i = 0;
    let mut prev_j = 0;
    for (bi, bj, size) in &blocks {
        push_gap(
            &mut edits, corrected, &byte_a, &byte_b, prev_i, prev_j, *bi, *bj,
        );
        prev_i = bi + size;
        prev_j = bj + size;
    }
    push_gap(
        &mut edits, corrected, &byte_a, &byte_b, prev_i, prev_j, n, m,
    );
    edits
}

#[allow(clippy::too_many_arguments)]
fn push_gap(
    edits: &mut Vec<(usize, usize, String)>,
    corrected: &str,
    byte_a: &[usize],
    byte_b: &[usize],
    i0: usize,
    j0: usize,
    i1: usize,
    j1: usize,
) {
    if i0 == i1 && j0 == j1 {
        return;
    }
    edits.push((
        byte_a[i0],
        byte_a[i1],
        corrected[byte_b[j0]..byte_b[j1]].to_string(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_text_yields_no_edits() {
        assert!(char_diff_edits("你好世界", "你好世界").is_empty());
    }

    #[test]
    fn replace_insert_delete() {
        // 替换：己→已
        let e = char_diff_edits("他己经", "他已经");
        assert_eq!(e, vec![(3, 6, "已".to_string())]);
        // 插入
        let e = char_diff_edits("他已经", "他已经了");
        assert_eq!(e, vec![(9, 9, "了".to_string())]);
        // 删除
        let e = char_diff_edits("已经的的", "已经的");
        assert_eq!(e, vec![(9, 12, "".to_string())]);
    }

    #[test]
    fn edits_reconstruct_corrected() {
        // 不变式：按编辑列表重放必须得到纠正文本
        for (a, b) in [
            ("他己经走了。", "他已经走了。"),
            ("中华人民共和过", "中华人民共和国"),
            ("通过这件事使我明白", "这件事使我明白"),
        ] {
            let mut rebuilt = String::new();
            let mut pos = 0;
            for (s, e, corr) in char_diff_edits(a, b) {
                rebuilt.push_str(&a[pos..s]);
                rebuilt.push_str(&corr);
                pos = e;
            }
            rebuilt.push_str(&a[pos..]);
            assert_eq!(rebuilt, b, "diff {a:?} -> {b:?} 重放不一致");
        }
    }
}
