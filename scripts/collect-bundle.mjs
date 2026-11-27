// 把 tauri build 產出的 .dmg 與 .app 複製到專案根目錄的 release/。
// 用法：node scripts/collect-bundle.mjs [rust target triple]，不帶參數表示本機架構。
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join, relative } from "node:path";

const root = join(import.meta.dirname, "..");
const target = process.argv[2];
const bundleDir = join(root, "src-tauri", "target", ...(target ? [target] : []), "release", "bundle");
const outDir = join(root, "release");

const picks = [
  ["dmg", (name) => name.endsWith(".dmg")],
  ["macos", (name) => name.endsWith(".app")],
];

mkdirSync(outDir, { recursive: true });
let count = 0;
for (const [sub, match] of picks) {
  const dir = join(bundleDir, sub);
  if (!existsSync(dir)) continue;
  for (const name of readdirSync(dir).filter(match)) {
    const dest = join(outDir, name);
    rmSync(dest, { recursive: true, force: true });
    // ditto 會保留 .app 內的符號連結、權限與簽章屬性
    execFileSync("ditto", [join(dir, name), dest]);
    console.log(`→ ${relative(root, dest)}`);
    count++;
  }
}
if (count === 0) {
  console.error(`在 ${relative(root, bundleDir)} 找不到 .dmg 或 .app`);
  process.exit(1);
}
