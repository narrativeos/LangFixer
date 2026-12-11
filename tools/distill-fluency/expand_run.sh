#!/bin/sh
# ③ 扩容一整夜的驱动(遗留 42 ③):collect 分波 ↔ scrape_govcn 续抓并行。
# gold 生成是追加稳定的(逐句独立种子),scrape 续抓后重生成 gold 只追加新行,
# collect 续跑按 (source,row) 跳过已完成行 → 任意波次中断/重启安全。
#
# 用法:  sh expand_run.sh <截止 epoch>
# 前置:  nohup python3 datasets/scrape_govcn.py --docs 4000 \
#            --out tools/distill-fluency/data/govcn_clean.txt --delay 0.3 &
# 行为:  等当前 collect 波收尾 → 重生成 gold_govcn.json → collect
#        (--sources proddetect,govcn;workers 按网关 429 情况 4→8→12 调)
#        → 循环直到截止/无新行;收尾时停掉 scrape。
set -u
REPO=$(cd "$(dirname "$0")/../.." && pwd)
cd "$REPO" || exit 1
END=$1
WORKERS=${WORKERS:-12}
LOG=${LOG:-/tmp/distill_expand.log}
say() { echo "[$(date '+%H:%M:%S')] $*" >> "$LOG"; }
scrape_alive() { ps ax -o command= | grep -q "[s]crape_govcn.py"; }
collect_alive() { ps ax -o command= | grep -q "[d]istill-fluency/collect.py"; }
now() { date +%s; }
say "expand_run start (end=$END, workers=$WORKERS)"
while [ "$(now)" -lt "$END" ]; do
  alive_start=0; scrape_alive && alive_start=1
  while collect_alive && [ "$(now)" -lt "$END" ]; do sleep 30; done
  if [ "$(now)" -ge "$END" ] && collect_alive; then
    say "deadline during wave → 收波"
    ps ax -o pid,command | grep "[d]istill-fluency/collect.py" | awk '{print $1}' | xargs kill 2>/dev/null
    break
  fi
  python3 tools/distill-fluency/expand_gold.py --govcn >> "$LOG" 2>&1 || { say "regen fail"; break; }
  say "collect wave (scrape=$alive_start)"
  python3 tools/distill-fluency/collect.py --sources proddetect,govcn --workers "$WORKERS" >> "$LOG" 2>&1
  say "collect wave done"
  if scrape_alive; then sleep 60; continue; fi
  if [ "$alive_start" = 1 ]; then alive_start=0; continue; fi
  break
done
if scrape_alive; then ps ax -o pid,command | grep "[s]crape_govcn.py" | awk '{print $1}' | xargs kill 2>/dev/null; say "scrape stopped"; fi
say "expand_run end"
