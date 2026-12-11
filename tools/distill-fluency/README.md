# ③ 蒸馏标量表管线(40 MB 形态)

把 Qwen4-35B 教师(经 gateway 的 fluency PPL 差分)的判断蒸馏成**字级标量表**,
让 ⑤ 流畅性复核不再依赖 35B 网关。教师侧口径零重造:`score_pairs.score_text`
(整句 logP 求和)经 `rerank-vs-fluency/ab_eval.py` 的重试包装复用;判定口径
(1.0 nat 定案线三分)与 `gec-core/src/fluency.rs` 一致。

## 表形态设计(依据)

**编辑实例上下文表**(不是句级表):⑤ 的判断单位是「错误句 → 修正句」,而
修正 = 句子上一个或几个编辑。教师 Δ 在编辑粒度可分解(隔离句归因),表按
编辑实例建键、按句对求和,天然复用「原文更顺剔错 / 灰区复查」三分:

- **键** = blake2b-8(64 位)over `深度 w | 左 w 字符 | op | 原片段 | 修正片段 | 右 w 字符`,
  w ∈ {3,2,1,0} 四级:w=0 是无上下文的「字对规则」层(主力,覆盖广),
  w=3 是近逐字记忆层( specificity 高、回退兜底);
- **值** = 同键实例的 Δ 均值(f32)+ 出现次数(u32);
- **查表** = 句对 Δ̂ = Σ 编辑 Δ̂ᵢ;每编辑从 w=3 向 w=0 回退;全部落空 → 0(未知不定案);
- **为何不是句级表**:句对数以亿计、无重复可记;编辑实例的键空间是混淆字对 ×
  上下文,正是教师判别力的载体(词表混淆对的字面形态);
- **为何 40 MB 是上限不是目标**:首版数据(11 金集 + 合成增补)只需 ~2 MB;
  剩余预算留给扩容(更多语料 / 词频特征 / count 加权),见下。

## 管线(顺序执行)

```bash
# ① 真实金集教师打分(逐编辑隔离句归因;可续跑)
python3 tools/distill-fluency/collect.py --workers 4
# ② 合成增补:混淆对在新语境(污染句)上的教师补标——评估侧缺口全在
#    训练未见过的同音/形近对;对身份是先验、标签是现打分,不泄漏评测句
python3 tools/distill-fluency/augment.py --workers 4
# ③ 口径定稿:全部行隔离句归因(教师自身分解口径;--redo-multi 可切修正语境)
python3 tools/distill-fluency/collect.py --redo-isolated --workers 4
# ④ 建表(默认 fluency_edits_v2.bin;count 加权收缩 K=1 定稿,--ngram-base 留位)
python3 tools/distill-fluency/build_table.py
# ⑤ 验证(全离线:教师标签用 A/B 缓存 + gray380 detail;数字见 REPORT.md)
python3 tools/distill-fluency/validate.py
```

**扩容轮(2026-12-12 夜,遗留 42 ③)**——两新源 gold 同构生成后同法入池:

```bash
nohup python3 datasets/scrape_govcn.py --docs 4000 \
    --out tools/distill-fluency/data/govcn_clean.txt --delay 0.3 &
python3 tools/distill-fluency/expand_gold.py --prod     # 生产检测库 330 真实对
python3 tools/distill-fluency/expand_gold.py --govcn    # 公文池已知位置注入
sh tools/distill-fluency/expand_run.sh <截止 epoch>     # 分波打分驱动
```

govcn gold 逐句独立种子 → 续抓后重生成追加稳定;collect 续跑按 (source,row)
跳过,任意波次中断安全。教师数据 18,838 → 191,712 行(×10.2),详见 REPORT.md
扩容节。

产物:`data/teacher_scores.jsonl`(入库,可续跑缓存)、
`table/fluency_edits_v1.bin`(LFTAB01 二进制,入库)。

## 首版教训(写死在管线里,迭代详表见 REPORT.md)

1. **合成方向**:首轮在干净句上做 `src→ref` 替换——「这里 src 本对,换掉多差」,
   多为负标签,把真实错误实例淹没(命中掉到 35%)。改为**反向合成**:池句含
   `ref` → 污染成 `src` 得错误句,Δ = logP(干净) − logP(污染),与评估的
   「原文带错 → 修正」同向(augment.py `--purge-bad` 清首轮错向行)。
2. **查表回退方向**:深度键必须**从深到浅**回退(w=3 先查);首版反了,
   导致 w=0 均值标签永远压住上下文标签。
3. **覆盖是瓶颈**:符号命中 ≈ 覆盖率 × 查准率。首版 4 源对评估侧 44% 编辑
   落空(式→是 等常见混淆对不在金集里);扩到 9 源仍 39%,合成增补补平。
4. **词组级编辑分解**:评估侧未覆盖编辑全是词组级语法修正(的/地/得、
   虚词),不在字级混淆对金集里——查表落空后 difflib 字级分解求和兜底
   (gray380 定案率 77→93%)。
5. **标签口径**:隔离句归因(错误语境)与修正语境归因两口径都实现;
   gray380 上隔离句略优(79.2 vs 77.9)且与教师自身分解同口径 → 定稿隔离句
   (`collect.py --redo-isolated / --redo-multi`)。真正缺的是**语境条件化**
   的密编辑句教师数据——对照:教师自身在评测句上逐编辑分解 88.5%,
   表跨语境均值 79.2%(REPORT.md 主差距诊断)。

## 生产接入(下一步,未做)

`fluency.rs` 加 `TableScorer`:Rust 侧 `blake2` crate 复现同口径键(digest_size=8),
读 LFTAB01 表;⑤ 门控改为「表命中走查分、未命中/灰区回落 35B 网关或保留」。
表 2 MB 级,可随桌面端分发,生产不再强依赖 35B 可达性。

## 扩容路径(40 MB 预算内)

- ~~教师数据从 1.2 万句对扩到 10 万级~~ ✓ 已扩到 19.2 万行(×10.2,2026-12-12 夜);
- ~~count 加权聚合(低置信键收缩到全局均值)~~ ✓ 收缩到**深度 0 均值**(K=1 扫描
  定稿;gray380 符号 79.2→83.6 中贡献 +1.1pp);
- 键加字频/词频特征(混淆对的「常见度差」是方向先验);
- 句级 n-gram 底座(`build_table.py --ngram-base` 留位):把教师 logP 蒸到字
  2/3-gram 表作句级底座——残余 60 对失败里 37 对是全覆盖仍错号(标签质量),
  这是 40 MB 余量(26.7 MB)的主要去向;
- en/ja 金集(jfleg 等)同管线入表,⑤ 多语言共用。