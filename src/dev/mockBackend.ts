// 只在「瀏覽器開 vite dev」時載入的假後端，用來不開 Tauri 也能看畫面。正式建置不會引入。
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { FileResult, OutputFormat, ProgressEvent, ScanEntry, ScanResult, TrialRecord } from "../api/tauri";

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
  // 同後端的二分搜尋順序：WebP 有損 q50–100、AVIF q50–95，各最多 6 次
  const webpSteps = (png: boolean) => (png ? ["lossless_z6"] : ["lossy_75", "lossy_62", "lossy_69", "lossy_66", "lossy_68", "lossy_67"]);
  for (const e of conv) {
    if (canceled) break;
    send({ kind: "fileStarted", path: e.relPath });
    const failed = e.relPath.includes("scan-03");
    const larger = e.relPath.includes("arrow-left");
    const results: FileResult[] = [];
    for (const format of formats) {
      const isWebp = format === "webp";
      const [q, s, yuv] = e.ext === "png" ? [80, 3, "444"] : [75, 4, "420"];
      const avifName = avifSearch ? `avif_q66_s${s}_${yuv}` : `avif_q${q}_s${s}_${yuv}`;
      const searchQ = [73, 61, 67, 64, 66, 65];
      const trials = webpSteps(e.ext === "png");
      const steps = isWebp ? trials.length : avifSearch ? searchQ.length : 1;
      for (let t = 0; t < steps; t++) {
        const name = isWebp ? trials[t] : avifSearch ? `avif_q${searchQ[t]}_s${s}_${yuv}` : avifName;
        send({ kind: "trialStarted", path: e.relPath, format, index: t + 1, total: isWebp ? (e.ext === "png" ? 9 : 8) : avifSearch ? 6 : 1, name });
        await sleep(isWebp ? 250 : 400);
      }
      const out = larger ? Math.round(e.size * 1.1) : Math.round(e.size * (isWebp ? 0.45 : 0.32));
      // 假的試轉明細：採用的那組與結果一致，其他組比它大（畫質較高）或比它小（未達 40 dB）
      const rec = (name: string, k: number, psnr: number | "inf"): TrialRecord => ({
        name, bytes: Math.round(out * k), psnr, tier: psnr === "inf" || psnr >= 40 ? 40 : 35, error: null,
      });
      const trialList: TrialRecord[] = failed
        ? [] // 同後端：解碼失敗時沒有試轉
        : isWebp && e.ext === "png"
          ? [rec("lossless_z6", 1, "inf")]
          : isWebp
            ? [rec("lossy_75", 1.25, 43.1), rec("lossy_62", 0.8, 38.6), rec("lossy_69", 1.04, 40.6), rec("lossy_66", 0.94, 39.6), rec("lossy_68", 1, 40.2), rec("lossy_67", 0.97, 39.9)]
            : avifSearch
              ? [[73, 1.2, 42.4], [61, 0.82, 38.9], [67, 1.03, 40.6], [64, 0.93, 39.6], [66, 1, 40.2], [65, 0.97, 39.9]].map(([sq, k, p]) => rec(`avif_q${sq}_s${s}_${yuv}`, k, p))
              : [rec(avifName, 1, 41.3)];
      results.push({
        path: e.relPath, format, status: failed ? "failed" : larger ? "larger" : "ok", written: !failed,
        origBytes: e.size, outBytes: failed ? null : out, psnr: failed ? null : isWebp && e.ext === "png" ? "inf" : isWebp || avifSearch ? 40.2 : 41.3,
        tier: failed ? null : 40, trial: failed ? null : isWebp ? (e.ext === "png" ? "lossless_z6" : "lossy_68") : avifName,
        outputPath: failed ? null : `/tmp/${e.outputBase}.${format}`, sourcePath: e.absPath, sourceDeleted: false,
        error: failed ? "無法解碼：檔案內容不是有效的 JPEG" : null, trials: trialList,
      });
    }
    send({ kind: "fileDone", path: e.relPath, results });
  }
  send({ kind: "jobDone", canceled, elapsedMs: Date.now() - t0, error: null });
}

/** 比對畫面用的假預覽：依路徑畫一張圖，輸出檔（.webp／.avif）用低畫質 JPEG 壓一次，差異看得出來 */
async function fakePreview(path: string): Promise<ArrayBuffer> {
  const rel = path.replace(/^.*\/img(-optimized)?\//, "").replace(/^\/tmp\//, "").replace(/(\.[a-z]+)+$/i, "");
  const icon = rel.startsWith("icons/");
  const [w, h] = icon ? [64, 64] : [1200, 800];
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d")!;
  const hue = [...rel].reduce((n, ch) => (n * 31 + ch.charCodeAt(0)) % 360, 7);
  if (icon) {
    g.strokeStyle = "#1F5A94";
    g.lineWidth = 5;
    g.lineCap = "round";
    g.beginPath();
    g.arc(27, 27, 16, 0, Math.PI * 2);
    g.moveTo(39, 39);
    g.lineTo(54, 54);
    g.stroke();
  } else {
    const grad = g.createLinearGradient(0, 0, w, h);
    grad.addColorStop(0, `hsl(${hue} 60% 30%)`);
    grad.addColorStop(1, `hsl(${(hue + 120) % 360} 70% 70%)`);
    g.fillStyle = grad;
    g.fillRect(0, 0, w, h);
    g.fillStyle = "#fff";
    g.font = "600 72px -apple-system, sans-serif";
    g.fillText(rel, 60, 140);
    g.font = "12px -apple-system, sans-serif";
    g.fillText("細字最容易看出壓縮痕跡：假後端的示範圖", 64, 180);
    g.strokeStyle = "rgba(255,255,255,.6)";
    for (let i = 0; i < 40; i++) {
      g.beginPath();
      g.moveTo(64, 220 + i * 3 + 0.5);
      g.lineTo(560, 220 + i * 3 + 0.5);
      g.stroke();
    }
  }
  const lossy = /\.(webp|avif)$/.test(path) && !(icon && path.endsWith(".webp"));
  const blob = await new Promise<Blob>((ok) => c.toBlob((b) => ok(b!), lossy ? "image/jpeg" : "image/png", path.endsWith(".avif") ? 0.5 : 0.3));
  return blob.arrayBuffer();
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
      case "preview_image": return fakePreview(a.path);
      case "plugin:path|resolve_directory": return "/Users/demo";
      case "plugin:dialog|open": return "/Users/demo/Projects/site/public/img";
      case "plugin:event|listen": return 1;
      default: console.info("[mock] 未處理的指令", cmd, args); return null;
    }
  });
}
