# PLE 真表 × ngram_hash 乘数派生对照报告

**日期**:2026-12-12 批「可以」· 执行 2026-12-13
**对象**:`tools/ngram-trial/ngram_hash.py`(Qwen4 PLE 表行号哈希独立移植)
**真表**:训练机 192.168.1.100 `/mnt/data/services/Strata/models/qwen4-35b-a3b/Qwen4-35B-A3B-PLE-Q8_0.gguf`(21.76 GB,CPU 侧 mmap 读取,不占 3090、不动 Strata 服务;R9700 未碰)
**三态判定**:**派生有误 → 已修复**(修复前后对照见下)

---

## 1. 真表结构(从 GGUF 实测,非猜测)

GGUF v3,单张量 `per_layer_token_embd.weight`,**160,003,086 行 × 128 维,Q8_0**
(ggml type 8;34 B/块 = fp16 标度 + 32×int8;文件字节数 = 4096 头 + 640,012,344 块 × 34,分毫不差)。
元数据里直接存着真表的地面真值:

| 元数据键 | 值 |
|---|---|
| `qwen4exp.ple.layer_multipliers` | `[23703573157769, 20109073645365, 8052911324071]` |
| `qwen4exp.ple.head_vocab_sizes` | 16 个质数:`10000019 … 10000339` |
| `qwen4exp.ple.head_offsets` | 累积偏移,总行数 160,003,086 |

对照 transformers 主干 `modeling_qwen4_moe.py` 的 `Qwen4MoeTextNGramEmbedding`,真实方案是:

- **16 个 n-gram 头** = (ngram_size−1) × heads_per_ngram(2-gram 8 头 + 3-gram 8 头),每头 **128 维**(不是 8 头 × 256 维);
- 每头**独立质数行空间**:`_find_nth_prime_after(9,999,999, k)`,k = ple_layer_index×16 + head_idx + 1;本模型唯一 PLE 层(`ple_layer_ids=[2]`,1-based)→ ple_layer_index=0;
- 乘数派生是 **splitmix64**,不是 numpy `default_rng`:
  `half_bound = ((2⁶³−1)//248320)//2`,`base_seed = 1234 + 10007×ple_layer_index`,`mult_s = 2×(splitmix64(base_seed + GAMMA×(s+1)) mod half_bound) + 1`;
- 行号 = `mixed mod head_vocab_sizes[h] + head_offsets[h]`(每头独立质数取模),共享**一张**表;
- 3-gram 的 2-gram 头行号只用前两位置(`t0×m0 ⊕ t1×m1`);左端补位是 **EOS 248044**,不是 0。

## 2. 抽样规模

- 语料:`cscdns_scored_sum.json` 1500 条真实中文纠错句(src + fixed 共 3000 条文本),92,881 个 3-gram;
- 抽样(seed=0):**256 个 3-gram**(每 3-gram 产生 16 个头行号,共 4096 个行号,越界 0,16 头全覆盖);
- **24 对前缀配对**(共享 2-gram 前缀、第三 token 不同,共 48 个 3-gram 窗口);
- **512 个行向量** Q8_0 反量化(3-gram 头 8..15 抽样)+ 200 条随机行 × 4 块标度体检 + 边界行 0 与最后一行;
- 修复前后对照:同一批 256 个 3-gram 的 4096 个行号逐一比对。
- 复现:`python3 tools/ngram-trial/run_ple_verification.py`(本地驱动,远端跑 `verify_ple_rows.py`,原始 JSON 在 `ple_verify_output.json`)。

## 3. 判定依据(误差量级)

**A. 常量级(零容差,全等)**:移植派生 vs 真 GGUF 元数据——
乘数 3/3 全等、16 个头质数 16/16 全等、16 个头偏移全等、总行数 160,003,086 全等、
文件字节数与 Q8_0 布局精确吻合。**误差 = 0**(整数十进制逐位相等)。

**B. 行号结构**:256 个真 3-gram × 16 头 = 4096 行号全部落在真表行空间内,越界 0,16 头覆盖均匀。

**C. 前缀共享**:24/24 对的 2-gram 头行号一致且真表行可解码;24/24 对的 3-gram 头行号互异(判别性成立)。

**D. 行向量(Q8_0 噪声下的结构一致性)**:512 个抽样行全部可解码,标度全正
(0.00231..0.00892),128 维范数 2.294..3.664(均值 2.804,分布紧、无离群);
边界行 0(范数 3.053)与最后一行(范数 2.821)同样可解码。Q8_0 的 fp16 标度噪声
(~1e-3 量级)远小于头间结构差异,足够判定——**不需要 HF 无损版**。

**E. 修复前后对照(判定「旧派生有误」的直接证据)**:
同一 256 个 3-gram,旧派生(8 头 × 1,250,048 均分、numpy rng 乘数)vs 新派生:
- 精确行号重合 **0 / 4096**;
- 旧行号落入新对应头行区间的仅 256/4096 = 6.25% ≈ 随机水平(1/16);
- 行号绝对距离:均值 74,936,838、最小 9,509、最大 151,083,327(160M 行空间内均匀散布)。

示例 3-gram `[97279, 3709, 96051]`:

| | 头 0 行号 | 头 1 行号 | 头 2 行号 |
|---|---|---|---|
| 旧(修复前) | 831,509 | 2,081,557 | 3,331,605 |
| 新(修复后,3-gram 头 8..15) | 80,161,808 | 93,849,005 | 108,512,190 |

## 4. 修复内容(`ngram_hash.py` 重写)

1. 乘数:8 头假设的 numpy `default_rng(10007×2)` → **splitmix64、seed=1234、
   base_seed = 1234 + 10007×ple_layer_index**(与 transformers `_build_layer_multipliers` 逐位一致);
2. 头布局:8 头 × 256 维均分 → **16 头 × 128 维**(2-gram 8 头 + 3-gram 8 头);
3. 取模:统一 `% 1,250,048` → **每头独立质数取模 + 累积偏移**(`find_nth_prime_after(9,999,999, k)`);
4. 补位:0 → **EOS 248044**;
5. 自检加回归锚点:`MULTS` 必须与真 GGUF 的 `qwen4exp.ple.layer_multipliers` 全等,
   头质数/总行数同步锚定(10000019.. / 160,003,086)。
6. 派生核心改为纯 Python(远端 100 无 numpy 也能跑),numpy 只在批处理包装里惰性引入。

自检通过:`python3 tools/ngram-trial/ngram_hash.py`(本机 /tmp/q4-tokenizer.json 在位,
tokenizers 已装)——打印乘数与真 GGUF 全等、样例行号 16 头。

## 5. 产物清单

- `ngram_hash.py` — 修复后的派生(含真表回归锚点)
- `verify_ple_rows.py` — 远端验证脚本(纯 Python,在 100 上跑,mmap 只读)
- `run_ple_verification.py` — 本地驱动(抽样 → scp → ssh → 汇总)
- `ple_verify_output.json` — 本次运行的原始 JSON 报告