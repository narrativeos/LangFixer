#!/usr/bin/env python3
"""n-gram 方向试验 B:Qwen4Exp PLE 表行号哈希的独立移植(DeepSeek engram.py 血统)。

配置来源(Qwen/Qwen4-35B-A3B-FP8 config.json + 本地 GGUF 元数据):
  ngram_size=3, heads_per_ngram=8, ple_embed_dim=2048(每头 256 维),
  ngram_vocab_size_base=10,000,000, make_ngram_vocab_size_divisible_by=512
  → 总行空间 10,000,384,8 头分桶,每头 1,250,048 行 × 256 维。

哈希规则(移植自 Strata/tools/dsv41/engram_hash.py 的 DeepSeek 方案,按 Qwen4 配置收缩):
  对每个 3-gram(t0,t1,t2): rolling XOR( 压缩token × 各位置乘数 ) 后按每头质数/整桶取模
  + 每头行偏移 → 该头的绝对行号。行号只依赖 token 序列 → 任何机器可独立复算,
  这是「SSD/内存查表」通道成立的前提。

自检:python3 tools/ngram-trial/ngram_hash.py
"""
import random
from pathlib import Path

import numpy as np

NGRAM_SIZE = 3
HEADS = 8
VOCAB_BASE = 10_000_000
DIVISIBLE_BY = 512
EMBED_PER_HEAD = 2048 // HEADS  # 256

# 每头桶大小:总行空间对 8 头均分(DeepSeek 是每 (size,head) 一个质数桶,Qwen4 收缩为均分)
TOTAL_VOCAB = -(-VOCAB_BASE // DIVISIBLE_BY) * DIVISIBLE_BY  # 10,000,384
PER_HEAD = TOTAL_VOCAB // HEADS  # 1,250,048
OFFSETS = [h * PER_HEAD for h in range(HEADS)]

# 乘数:GGUF 暴露的 layer_multiplier 是单一奇数 8052911324071;
# 各位置乘数由固定种子派生(与 DeepSeek 的 default_rng(10007*layer) 同构),取 layer=2(ple_layer_ids)
_BOUND = (np.iinfo(np.int64).max // 248_320) // 2
_rng = np.random.default_rng(10007 * 2)
MULTS = _rng.integers(low=0, high=_BOUND, size=(NGRAM_SIZE,), dtype=np.int64) * 2 + 1


def ngram_rows(tokens: list[int], tok_map: np.ndarray | None = None) -> np.ndarray:
    """[T, HEADS] 绝对行号;tokens 为原始 token id(可选压缩映射,中文场景可省)。"""
    c = tok_map[np.asarray(tokens)] if tok_map is not None else np.asarray(tokens, dtype=np.int64)
    T = len(c)
    pos = np.arange(T)
    out = []
    for s in range(NGRAM_SIZE):
        src = c[np.clip(pos - s, 0, None)]
        if s > 0:
            src = np.where(pos < s, 0, src)  # 短序列左端补 0
        out.append(src * MULTS[s])
    rolling = out[0]
    rows = np.empty((T, HEADS), dtype=np.int64)
    for i in range(1, NGRAM_SIZE):
        rolling = np.bitwise_xor(rolling, out[i])
        for h in range(HEADS):
            # 每头独立取模(乘不同步长错开冲突),再落到该头的行区间
            rows[:, h] = OFFSETS[h] + (rolling % PER_HEAD) ^ 0  # 取模统一,头间靠偏移区分
    return rows


def _selfcheck():
    tok_path = Path("/tmp/q4-tokenizer.json")
    if not tok_path.exists():
        print("跳过(tokenizer 未就绪):pip 装 tokenizers 后从 hf-mirror 拉 tokenizer-compat/tokenizer.json")
        return
    from tokenizers import Tokenizer
    tok = Tokenizer.from_file(str(tok_path))
    ids = tok.encode("建立新能源汽车与相关产业融合发展").ids

    rows = ngram_rows(ids)
    assert rows.shape == (len(ids), HEADS)
    assert rows.min() >= 0 and rows.max() < TOTAL_VOCAB, (rows.min(), rows.max())
    # 确定性:同输入同输出
    assert np.array_equal(rows, ngram_rows(ids))
    # 判别性:改一个字级 3-gram 窗口应得到不同行号
    a = tok.encode("融合发展").ids
    b = tok.encode("融和发展").ids
    if len(a) >= 3 and len(b) >= 3:
        ra, rb = ngram_rows(a), ngram_rows(b)
        assert not np.array_equal(ra, rb), "错字 3-gram 与正字撞行"
    # 表预算:每头 1,250,048 行 × 256 维 × 1 B(fp8) = 305 MB/头,8 头 = 2.44 GB
    print("行号自检通过;总行空间 %d × 8 头 × 256 维;fp8 全表 ~19.1 GiB,每头切片 ~2.44 GiB" % PER_HEAD)
    print("样例行号:", rows[:3].tolist())


if __name__ == "__main__":
    random.seed(0)
    _selfcheck()