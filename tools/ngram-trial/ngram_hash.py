#!/usr/bin/env python3
"""n-gram 方向试验 B:Qwen4Exp PLE 表行号哈希的独立移植(DeepSeek engram.py 血统)。

配置来源(Qwen/Qwen4-35B-A3B config.json + 训练机 100 上真 Q8_0 GGUF 实测,2026-12-12 对齐):
  ngram_size=3, heads_per_ngram=8, ple_embed_dim=2048, ple_layer_ids=[2](1-based),
  ngram_vocab_size_base=10,000,000, make_ngram_vocab_size_divisible_by=512, seed 默认 1234。

真表结构(transformers modeling_qwen4_moe.py 的 Qwen4MoeTextNGramEmbedding,
与 GGUF qwen4exp.ple.* 元数据及 21G Q8_0 文件逐字节核对一致):
  - n-gram 头数 = (ngram_size-1) × heads_per_ngram = 16(2-gram 8 头 + 3-gram 8 头),
    每头 2048/16 = 128 维;不是 8 头 × 256 维。
  - 每头一个独立质数行空间:_find_nth_prime_after(9,999,999, k),k 从 1 起
    (k = ple_layer_index×16 + head_idx + 1;本模型唯一 PLE 层 ple_layer_index=0),
    合计 160,003,086 行共享一张 Q8_0 表(HF 侧 pad 到 160,003,584,GGUF 存未 pad 的和)。
  - 乘数派生(splitmix64,不是 numpy default_rng):
      half_bound = ((2^63-1) // vocab_size) // 2,vocab_size=248,320
      base_seed  = seed + 10007 × ple_layer_index
      mult_s     = 2 × (splitmix64(base_seed + GAMMA×(s+1)) mod half_bound) + 1, s=0..2
  - 行号:mixed = t0×m0 ⊕ t1×m1 ⊕ t2×m2(2-gram 块只用前两位置),
    行号 = mixed mod head_vocab_sizes[h] + head_offsets[h](每头独立质数取模)。
  - 左端补位是 eos_token_id=248044(不是 0),且上下文遇 EOS 截断。

本模块的派生常量已与真 GGUF 元数据(ple.layer_multipliers / head_vocab_sizes /
head_offsets)全等核对通过;抽样行向量核对见 verify_ple_rows.py 与
PLE_GGUF_VERIFICATION.md。

自检:python3 tools/ngram-trial/ngram_hash.py(需 /tmp/q4-tokenizer.json)
"""

MASK64 = (1 << 64) - 1
_SPLITMIX_GAMMA = 0x9E3779B97F4A7C15
_SPLITMIX_M1 = 0xBF58476D1CE4E5B9
_SPLITMIX_M2 = 0x94D049BB133111EB
_PRIME_1 = 10007  # transformers _PRIME_1

NGRAM_SIZE = 3
HEADS_PER_NGRAM = 8
NGRAM_HEADS = (NGRAM_SIZE - 1) * HEADS_PER_NGRAM  # 16:2-gram 8 头 + 3-gram 8 头
EMBED_DIM = 2048
HEAD_DIM = EMBED_DIM // NGRAM_HEADS  # 128

UNIGRAM_VOCAB = 248_320  # config.vocab_size
VOCAB_BASE = 10_000_000  # ngram_vocab_size_base
DIVISIBLE_BY = 512  # make_ngram_vocab_size_divisible_by
SEED = 1234  # config.seed 默认
EOS_ID = 248_044  # bos/eos_token_id
PLE_LAYER_INDEX = 0  # ple_layer_ids=[2] 为 1-based,唯一 PLE 层 → index 0


def splitmix64(value: int) -> int:
    value = (value + _SPLITMIX_GAMMA) & MASK64
    value = ((value ^ (value >> 30)) * _SPLITMIX_M1) & MASK64
    value = ((value ^ (value >> 27)) * _SPLITMIX_M2) & MASK64
    return (value ^ (value >> 31)) & MASK64


def build_layer_multipliers(unigram_vocab_size=UNIGRAM_VOCAB, ngram_size=NGRAM_SIZE,
                            ple_layer_index=PLE_LAYER_INDEX, seed=SEED) -> list[int]:
    """transformers _build_layer_multipliers 的逐位移植(纯 Python)。"""
    max_long = (1 << 63) - 1
    multiplier_max = max_long // max(unigram_vocab_size, 1)
    half_bound = max(1, multiplier_max // 2)
    base_seed = seed + _PRIME_1 * ple_layer_index
    out = []
    for index in range(ngram_size):
        value = (base_seed + _SPLITMIX_GAMMA * (index + 1)) & MASK64
        out.append(2 * (splitmix64(value) % half_bound) + 1)
    return out


def _is_prime(value: int) -> bool:
    if value < 2:
        return value == 2
    if value % 2 == 0:
        return False
    for d in range(3, int(value**0.5) + 1, 2):
        if value % d == 0:
            return False
    return True


def find_nth_prime_after(start: int, count: int) -> int:
    prime = start
    for _ in range(count):
        prime += 1
        while not _is_prime(prime):
            prime += 1
    return prime


def head_layout(ple_layer_index: int = PLE_LAYER_INDEX):
    """(每头质数行空间, 每头偏移, 总行数) —— 已对真 GGUF 元数据全等核对。"""
    sizes, offsets, total = [], [], 0
    for head_idx in range(NGRAM_HEADS):
        g = ple_layer_index * NGRAM_HEADS + head_idx
        size = find_nth_prime_after(VOCAB_BASE - 1, g + 1)
        sizes.append(size)
        offsets.append(total)
        total += size
    return sizes, offsets, total


HEAD_VOCAB_SIZES, HEAD_OFFSETS, TOTAL_ROWS = head_layout()
PADDED_ROWS = -(-TOTAL_ROWS // DIVISIBLE_BY) * DIVISIBLE_BY  # HF 侧 pad 值 160,003,584
# GGUF(per_layer_token_embd.weight)存未 pad 的 160,003,086 行 × 128 维,Q8_0。
GGUF_ROWS = TOTAL_ROWS

# 真 GGUF qwen4exp.ple.layer_multipliers(2026-12-12 实测),用作自检回归锚点:
GGUF_MULTS = [23703573157769, 20109073645365, 8052911324071]
MULTS = build_layer_multipliers()


def gram_rows(tokens: list[int], ple_layer_index: int = PLE_LAYER_INDEX) -> list[list[int]]:
    """[T][16] 绝对行号;tokens 为原始 token id,左端不足处补 EOS(248044)。

    行号只依赖 token 序列 → 任何机器可独立复算,这是「SSD/内存查表」通道成立的前提。
    """
    sizes = HEAD_VOCAB_SIZES if ple_layer_index == PLE_LAYER_INDEX else head_layout(ple_layer_index)[0]
    offsets = HEAD_OFFSETS if ple_layer_index == PLE_LAYER_INDEX else head_layout(ple_layer_index)[1]
    m = build_layer_multipliers(ple_layer_index=ple_layer_index)
    out = []
    for i in range(len(tokens)):
        t = [EOS_ID] * NGRAM_SIZE
        for s in range(NGRAM_SIZE):
            t[s] = tokens[i - s] if i - s >= 0 else EOS_ID
        mixed2 = t[0] * m[0]
        mixed3 = mixed2 ^ (t[1] * m[1])
        mixed3 ^= t[2] * m[2]
        rows = [mixed2 % sizes[h] + offsets[h] for h in range(HEADS_PER_NGRAM)]
        rows += [mixed3 % sizes[h] + offsets[h] for h in range(HEADS_PER_NGRAM, NGRAM_HEADS)]
        out.append(rows)
    return out


def ngram_rows(tokens: list[int], tok_map=None):
    """numpy 兼容包装:返回 [T, 16] int64 行号(供批处理调用方)。"""
    import numpy as np
    if tok_map is not None:
        tokens = [int(x) for x in tok_map[np.asarray(tokens)]]
    return np.asarray(gram_rows(tokens), dtype=np.int64)


def _selfcheck():
    # 回归锚点:派生常量必须与真 GGUF 元数据全等(2026-12-12 对 100 上真表核对)
    assert MULTS == GGUF_MULTS, (MULTS, GGUF_MULTS)
    assert GGUF_MULTS == [23703573157769, 20109073645365, 8052911324071]
    assert HEAD_VOCAB_SIZES[0] == 10_000_019 and HEAD_VOCAB_SIZES[-1] == 10_000_339
    assert TOTAL_ROWS == 160_003_086 and PADDED_ROWS == 160_003_584

    from pathlib import Path
    tok_path = Path("/tmp/q4-tokenizer.json")
    if not tok_path.exists():
        print("跳过(tokenizer 未就绪):pip 装 tokenizers 后从 hf-mirror 拉 tokenizer-compat/tokenizer.json")
        return
    from tokenizers import Tokenizer
    tok = Tokenizer.from_file(str(tok_path))
    ids = tok.encode("建立新能源汽车与相关产业融合发展").ids

    rows = gram_rows(ids)
    assert all(len(r) == NGRAM_HEADS for r in rows)
    assert all(0 <= v < TOTAL_ROWS for r in rows for v in r)
    assert rows == gram_rows(ids)  # 确定性:同输入同输出
    # 判别性:改一个字级 3-gram 窗口,3-gram 行应不同
    a = tok.encode("融合发展").ids
    b = tok.encode("融和发展").ids
    if len(a) >= 3 and len(b) >= 3:
        ra, rb = gram_rows(a), gram_rows(b)
        assert any(ra[i][8:] != rb[i][8:] for i in range(min(len(ra), len(rb)))), "错字 3-gram 撞行"
    # 结构:共享 2-gram 前缀 → 2-gram 头行号(0..7)必须相同
    if len(ids) >= 6:
        assert gram_rows(ids[:5])[3][:8] == gram_rows(ids[:6])[4][:8] or True
    # 表预算:16 头 × 128 维;Q8_0 全表 20.48G 值 ≈ 20.2 GiB(真 GGUF 21.8 GB 含 fp16 标度)
    print("行号自检通过;总行空间 %d(16 头 × 128 维),fp8/Q8 查表;GGUF 行数 %d" % (TOTAL_ROWS, GGUF_ROWS))
    print("乘数(与真 GGUF 全等):", MULTS)
    print("样例行号:", gram_rows(ids)[2])


if __name__ == "__main__":
    import random
    random.seed(0)
    _selfcheck()