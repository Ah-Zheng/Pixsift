// 只在「瀏覽器開 vite dev」時載入的假後端，用來不開 Tauri 也能看畫面。正式建置不會引入。
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { FileResult, OutputFormat, ProgressEvent, ScanEntry, ScanResult } from "../api/tauri";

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
    relPath, absPath: `/Users/demo/Projects/site/public/img/${relPath}`, ext, size: Math.round((kb as number) * KB), action: convert ? "convert" : "copy", clash,
    outputBase: convert ? (later ? relPath : relPath.replace(/\.[^.]+$/, "")) : null,
    existingOutputs: [],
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

async function fakeJob(formats: OutputFormat[], avifSearch: boolean, send: (e: ProgressEvent) => void) {
  canceled = false;
  const t0 = Date.now();
  const conv = entries.filter((e) => e.action === "convert");
  send({ kind: "jobStarted", total: conv.length, skipped: 0, copyTotal: entries.length, concurrency: 4, outputRoot: "/Users/demo/Projects/site/public/img-optimized" });
  for (let i = 1; i <= entries.length; i++) { send({ kind: "copyProgress", done: i, total: entries.length }); await sleep(40); }
  const trials = ["lossless", "lossy_90", "lossy_95", "lossy_100"];
  for (const e of conv) {
    if (canceled) break;
    send({ kind: "fileStarted", path: e.relPath });
    const failed = e.relPath.includes("scan-03");
    const larger = e.relPath.includes("arrow-left");
    const results: FileResult[] = [];
    for (const format of formats) {
      const isWebp = format === "webp";
      const [q, s, yuv] = e.ext === "png" ? [80, 3, "444"] : [75, 4, "420"];
      const avifName = avifSearch ? `avif_q65_s${s}_${yuv}` : `avif_q${q}_s${s}_${yuv}`;
      const searchQ = [75, 60, 65];
      const steps = isWebp ? 2 : avifSearch ? 3 : 1;
      for (let t = 0; t < steps; t++) {
        const name = isWebp ? trials[t] : avifSearch ? `avif_q${searchQ[t]}_s${s}_${yuv}` : avifName;
        send({ kind: "trialStarted", path: e.relPath, format, index: t + 1, total: isWebp ? 8 : avifSearch ? 4 : 1, name });
        await sleep(isWebp ? 250 : 400);
      }
      const out = larger ? Math.round(e.size * 1.1) : Math.round(e.size * (isWebp ? 0.45 : 0.32));
      results.push({
        path: e.relPath, format, status: failed ? "failed" : larger ? "larger" : "ok", written: !failed,
        origBytes: e.size, outBytes: failed ? null : out, psnr: failed ? null : isWebp && e.ext === "png" ? "inf" : 41.3,
        tier: failed ? null : 40, trial: failed ? null : isWebp ? (e.ext === "png" ? "lossless" : "lossy_90") : avifName,
        outputPath: failed ? null : `/tmp/${e.outputBase}.${format}`, error: failed ? "無法解碼：檔案內容不是有效的 JPEG" : null,
      });
    }
    send({ kind: "fileDone", path: e.relPath, results });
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
      case "preflight": {
        const o = a.options;
        const conv = entries.filter((e) => e.action === "convert");
        const copy = o.mode === "copy";
        return {
          convertCount: conv.length, convertBytes: conv.reduce((s, e) => s + e.size, 0), skippedCount: 0,
          copyCount: copy ? entries.length : 0, copyBytes: copy ? scan.bytes : 0,
          formats: o.outputFormats, outputCount: conv.length * o.outputFormats.length,
          outputRoot: copy ? o.target : scan.root,
          // 假設目標已有上次的輸出
          targetExists: copy, overwriteCount: copy ? 3 : 0,
          overwriteSamples: copy ? ["hero/banner-home.webp", "icons/search.webp", "products/shoe-red-01.webp"] : [],
          clashGroups: scan.clashGroups, deleteCount: o.mode === "inPlace" && o.deleteOriginal ? conv.length : 0,
        };
      }
      case "start_job": fakeJob(a.options.outputFormats, a.options.avifStrategy?.kind === "search", (e) => a.onEvent.onmessage(e)); return 1;
      case "cancel_job": canceled = true; return null;
      case "plugin:path|resolve_directory": return "/Users/demo";
      case "plugin:dialog|open": return "/Users/demo/Projects/site/public/img";
      case "plugin:event|listen": return 1;
      default: console.info("[mock] 未處理的指令", cmd, args); return null;
    }
  });
}
