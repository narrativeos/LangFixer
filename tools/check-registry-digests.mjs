#!/usr/bin/env node
// CI 封存门（docs/EVAL_PROVIDERS.md §3）：datasets/registry/ 每个 manifest 的
// digest / 计数 / 句 id 侧表必须与 gold 内容一致（E1），否则拒并历史数字。
// digest 算法单一来源 = datasets/gold_registry.py：本脚本 shell 调
// registry_tool.py verify --json --all，**不在 JS 复刻哈希**。
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
if (!existsSync(path.join(root, "datasets", "registry"))) {
  console.error("registry 缺失：datasets/registry/ 不存在。"
    + "若是 gold 未封存，先跑 python3 datasets/registry_tool.py backfill 并提交 manifest。");
  process.exit(2);
}
const r = spawnSync("python3", ["datasets/registry_tool.py", "verify", "--json", "--all"],
  { cwd: root, encoding: "utf8" });
if (r.error) {
  console.error("registry_tool 调用失败:", r.error.message);
  process.exit(2);
}
let data;
try {
  data = JSON.parse(r.stdout);
} catch {
  console.error("registry_tool 输出非 JSON。stderr:", (r.stderr || "").trim());
  process.exit(2);
}
if (data.error) {
  console.error("registry 错误:", data.error);
  process.exit(2);
}
if (data.results.length === 0) {
  console.error("registry 为空（无任何 manifest）——封存门无从校验，先跑 backfill");
  process.exit(2);
}
let bad = 0;
for (const x of data.results) {
  console.log(`${x.ok ? "OK  " : "FAIL"} ${x.name}@${x.version} digest8=${x.digest8}`);
  for (const p of x.problems) {
    bad++;
    console.log(`     - ${p}`);
  }
}
console.log(`\nregistry：${data.results.length - bad}/${data.results.length} 通过`
  + `（共 ${data.results.length} 个封存版本）`);
process.exit(bad > 0 ? 1 : 0);
