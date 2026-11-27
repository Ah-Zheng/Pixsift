// 只在「瀏覽器開 vite dev」時載入的假後端，用來不開 Tauri 也能看畫面。正式建置不會引入。
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { FileResult, ProgressEvent, ScanEntry, ScanResult } from "../api/tauri";

const KB = 1024;
const entries: ScanEntry[] = [
  ["hero/banner-home.png", 2468], ["hero/banner.png", 1331], ["hero/banner.jpeg", 986],
  ["icons/close.png", 3.8], ["icons/close.jpg", 5.1], ["icons/search.png", 4.2], ["icons/arrow-left.png", 3.1],
  ["products/shoe-red-01.jpg", 1147], ["products/shoe-red-02.jpg", 1106],
  ["blog/2026/cover-team-photo.jpg", 864.2], ["legacy/scan-03.jpg", 2079],
  ["assets/logo.svg", 2.2], ["docs/diagram.gif", 410],
].map(([p, kb]) => {
  const relPath = p as string;
  const ext = relPath.split(".").pop()!.toLowerCase();
  const convert = ["png", "jpg", "jpeg"].includes(ext);
  const clash = /hero\/banner\.|icons\/close\./.test(relPath);
  const later = relPath.endsWith("banner.png") || relPath.endsWith("close.png");
  return {
    relPath, ext, size: Math.round((kb as number) * KB), action: convert ? "convert" : "copy", clash,
    outputRel: convert ? (later ? `${relPath}.webp` : relPath.replace(/\.[^.]+$/, ".webp")) : null,
  } as ScanEntry;
});

const scan: ScanResult = {
  kind: "folder", root: "/Users/demo/Projects/site/public/img", entries,
  total: entries.length, convertible: entries.filter((e) => e.action === "convert").length,
  copyOnly: entries.filter((e) => e.action === "copy").length, bytes: entries.reduce((s, e) => s + e.size, 0),
  clashGroups: ["hero/banner", "icons/close"],
};

let canceled = false;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function fakeJob(send: (e: ProgressEvent) => void) {
  canceled = false;
  const t0 = Date.now();
  const conv = entries.filter((e) => e.action === "convert");
  send({ kind: "jobStarted", total: conv.length, copyTotal: entries.length, concurrency: 4, outputRoot: "/Users/demo/Projects/site/public/img-optimized" });
  for (let i = 1; i <= entries.length; i++) { send({ kind: "copyProgress", done: i, total: entries.length }); await sleep(40); }
  const trials = ["lossless", "lossy_90", "lossy_95", "lossy_100"];
  for (const e of conv) {
    if (canceled) break;
    send({ kind: "fileStarted", path: e.relPath });
    for (let t = 0; t < 2; t++) { send({ kind: "trialStarted", path: e.relPath, index: t + 1, total: 8, name: trials[t] }); await sleep(250); }
    const failed = e.relPath.includes("scan-03");
    const larger = e.relPath.includes("arrow-left");
    const out = larger ? Math.round(e.size * 1.1) : Math.round(e.size * 0.45);
    const result: FileResult = {
      path: e.relPath, format: "webp", status: failed ? "failed" : larger ? "larger" : "ok", written: !failed,
      origBytes: e.size, outBytes: failed ? null : out, psnr: failed ? null : e.ext === "png" ? "inf" : 41.3,
      tier: failed ? null : 40, trial: failed ? null : e.ext === "png" ? "lossless" : "lossy_90",
      outputPath: failed ? null : `/tmp/${e.outputRel}`, error: failed ? "無法解碼：檔案內容不是有效的 JPEG" : null,
    };
    send({ kind: "fileDone", result });
  }
  send({ kind: "jobDone", canceled, elapsedMs: Date.now() - t0, error: null });
}

export function installMockBackend() {
  mockWindows("main");
  mockIPC((cmd, args) => {
    const a = args as Record<string, any>;
    switch (cmd) {
      case "cpu_count": return 8;
      case "scan_sources": return scan;
      case "start_job": fakeJob((e) => a.onEvent.onmessage(e)); return 1;
      case "cancel_job": canceled = true; return null;
      case "plugin:path|resolve_directory": return "/Users/demo";
      case "plugin:dialog|open": return "/Users/demo/Projects/site/public/img";
      case "plugin:event|listen": return 1;
      default: console.info("[mock] 未處理的指令", cmd, args); return null;
    }
  });
}
