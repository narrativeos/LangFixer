# n-gram 方向试验(2026-12-09/10)

背景:调研「借 Qwen4-35B-A3B 的 n-gram 成果改善校对」,结论是它的 PLE 表
(10M 行 × 2048 维,token 级 3-gram)不宜直接搬用,正确用法是**当流畅性教师**
+ 哈希架构模板。本目录是当时的最小实验与产物。

## 文件

- `score_pairs.py` —— 试验 A:对 CEC 金集句对做教师强制 PPL 差分打分。
  经 gateway 调 Qwen4-35B-A3B(`echo + logprobs`,prompt 区间 logP **求和**)。
  用法:`python3 tools/ngram-trial/score_pairs.py --gold datasets/cscdns_gold.json --only-sub --limit 1500 --workers 4`
- `ngram_hash.py` —— 试验 B:Qwen4Exp PLE 表行号哈希的独立移植
  (DeepSeek engram.py 血统,按 Qwen4 配置收缩:8 头 × 1,250,048 行 × 256 维)。
  自检:`python3 tools/ngram-trial/ngram_hash.py`(需 /tmp/q4-tokenizer.json)
- `cscdns_scored_sum.json` —— 1500 对打分明细(总和口径,最终证据)。
  已被取代的按 token 均一口径文件未保留。

## 结论(已固化进 `gec-core/src/fluency.rs`)

1. **信号**:CSCD 60 对 98%、CSCDNS 1500 对 89% 符号命中(修正文 Δ>0);
2. **口径**:必须整句 logP 求和(切分无关)——Qwen4 的 BPE 会因单字修改改变
   邻接切分(「即要」2 token /「既要」1 token),按 token 均值有偏(83% → 89%);
3. **校准**:阈值 1.0 nat 时 86% 可纯查分定案,约 10% 才需送 LLM 复查;
   失手多为金集质量或两可读变体(「融和/融合」「的地得」),非噪声;
4. **性能**:4 卡 R9700 实测 13 句/秒持续吞吐,2-4 并发;
5. **表资产**:本地 36 GB GGUF 不含 10M 行 PLE 表(转换时被剥);真表在
   R9700 checkpoint 的 2 个 Engram 分片(~19 GiB fp8),要用需按 safetensors
   头 + range 请求取切片。

## 已知未决

- 哈希移植的乘数派生(单一 layer_multiplier 的确切用法)未经真表切片对照;
- 蒸馏标量表(方向 1 的 40 MB 形态)管线未写;
- ~~`qwen3-rerank`(同机现成)与 fluency 打分的分工未定~~ **已定(2026-12-12)**:
  A/B 配对评测(fluency 占位)——qwen3-rerank 不占排序位。对称口径符号命中
  63.8%(CSCDNS)/42.9%(gray380),fluency 89%/89%;秩相关≈0;吞吐 2.2 vs 6.9
  句对/秒,B 不更省。reranker 度量 query-文档相关性,与「哪个更通顺」目标错位,
  调阈值救不回。它作为网关通用检索资产保留,gec-core 不新增依赖。
  详见 `tools/rerank-vs-fluency/RESULTS.md`。