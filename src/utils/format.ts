import type { FileResult, OutputFormat, Psnr, TrialRecord } from "../api/tauri";

/** 位元組轉成易讀大小，負值保留正負號。 */
export function formatSize(bytes: number): string {
  const sign = bytes < 0 ? "-" : "";
  const b = Math.abs(bytes);
  if (b >= 1024 * 1024) return `${sign}${(b / 1024 / 1024).toFixed(2)} MB`;
  if (b >= 1024) return `${sign}${(b / 1024).toFixed(1)} KB`;
  return `${sign}${Math.round(b)} B`;
}

export function formatDuration(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} 秒`;
  return `${Math.floor(s / 60)} 分 ${s % 60} 秒`;
}

/** 減少比例（%），原始為 0 時回傳 0。 */
export function savedPct(orig: number, out: number): number {
  return orig > 0 ? ((orig - out) / orig) * 100 : 0;
}

export const formatName = (f: OutputFormat) => (f === "webp" ? "WebP" : "AVIF");

/** 試轉名稱 → 畫面文字：lossless_z6 → 無損 z6（舊名 lossless 為 z9）、lossy_90 → q90、near_20 → 近無損 20、avif_q80_s3_444 → q80 s3 4:4:4 */
export function trialLabel(name: string | null): string {
  if (!name) return "—";
  const avif = name.match(/^avif_q(\d+)_s(\d+)_(\d)(\d)(\d)$/);
  if (avif) return `q${avif[1]} s${avif[2]} ${avif[3]}:${avif[4]}:${avif[5]}`;
  if (name === "lossless") return "無損 z9";
  const lossless = name.match(/^lossless_z(\d+)$/);
  if (lossless) return `無損 z${lossless[1]}`;
  const avifLossless = name.match(/^avif_lossless_s(\d+)$/);
  if (avifLossless) return `無損 s${avifLossless[1]}`;
  const lossy = name.match(/^lossy_(\d+)$/);
  if (lossy) return `q${lossy[1]}`;
  const near = name.match(/^near_(\d+)$/);
  if (near) return `近無損 ${near[1]}`;
  return name;
}

export type TrialTone = "chosen" | "warn" | "danger" | "muted";

/** 報告展開試轉時，說明這組為什麼被採用或沒被採用。規則同 src-tauri/src/select.rs。 */
export function trialVerdict(t: TrialRecord, r: FileResult): { text: string; tone: TrialTone } {
  if (t.error) return { text: `失敗：${t.error}`, tone: "danger" };
  if (r.status !== "failed" && t.name === r.trial) {
    if (r.status === "belowFloor") return { text: "分數最高，但仍未達 40 dB，沒有寫出", tone: "warn" };
    if (r.status === "larger") return { text: r.written ? "採用（全部比原圖大，取最小的）" : "最小的一組，但比原圖大，沒有寫出", tone: "chosen" };
    return { text: "採用", tone: "chosen" };
  }
  const tier = t.tier ?? 0;
  const chosenTier = r.status === "belowFloor" ? 40 : (r.tier ?? 40);
  if (tier < chosenTier) return chosenTier >= 40 ? { text: "未達 40 dB", tone: "warn" } : { text: "畫質較低", tone: "muted" };
  if (t.bytes !== null && t.bytes >= r.origBytes) return { text: "比原圖大", tone: "muted" };
  return { text: chosenTier >= 40 ? "達標，但比採用的大" : "同級，但比採用的大", tone: "muted" };
}

export function qualityLabel(psnr: Psnr | null): string {
  if (psnr === null) return "—";
  if (psnr === "inf") return "無損";
  return `有損 ${psnr.toFixed(1)} dB`;
}

/** 報告 CSV：欄位同畫面表格，數值保留原始位元組方便再計算。 */
export function toCsv(rows: FileResult[]): string {
  const esc = (v: string | number | null) => {
    const s = v === null ? "" : String(v);
    return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
  };
  const head = ["路徑", "格式", "原始(B)", "輸出(B)", "減少(B)", "壓縮率(%)", "PSNR", "Tier", "採用參數", "狀態", "已寫出", "錯誤"];
  const lines = rows.map((r) => {
    const saved = r.outBytes === null ? null : r.origBytes - r.outBytes;
    const pct = r.outBytes === null ? null : savedPct(r.origBytes, r.outBytes).toFixed(1);
    return [r.path, r.format, r.origBytes, r.outBytes, saved, pct, r.psnr, r.tier, r.trial, r.status, r.written ? "是" : "否", r.error]
      .map(esc)
      .join(",");
  });
  return [head.join(","), ...lines].join("\n");
}
