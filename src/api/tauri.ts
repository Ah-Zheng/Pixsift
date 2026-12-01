// 與 Rust 的 serde camelCase 型別對齊（src-tauri/src/scanner.rs、job.rs）
import { Channel, invoke } from "@tauri-apps/api/core";

/** inPlace：來源是資料夾時在資料夾內轉檔，是圖片時輸出到各自原圖旁 */
export type Mode = "copy" | "inPlace";
export type Layout = "sideBySide" | "perFormatFolder";
export type WhenLarger = "forceOutput" | "keepOriginal";
/** 沒有結果達到 40 dB 時：allow 照樣輸出最佳結果（不設下限）、lossless 改用無損、keepOriginal 不輸出 */
export type BelowFloor = "allow" | "keepOriginal" | "lossless";
export type OutputFormat = "webp" | "avif";
/** WebP 無損的壓縮力度（src-tauri/src/encoders/webp.rs 的 LosslessEffort）：balanced 為 -z 6、smallest 為 -z 9 */
export type LosslessEffort = "balanced" | "smallest";
/** AVIF 參數策略（src-tauri/src/encoders/avif.rs 的 AvifStrategy） */
export type AvifStrategy = { kind: "fixed" } | { kind: "search"; minQuality: number; maxQuality: number };

export interface ScanEntry {
  relPath: string;
  absPath: string;
  ext: string;
  size: number;
  action: "convert" | "copy";
  clash: boolean;
  /** 輸出相對路徑，不含輸出副檔名；各格式在後面加 .webp／.avif */
  outputBase: string | null;
  /** 原圖旁已有的同名輸出（webp、avif），代表轉過了 */
  existingOutputs: string[];
}

export interface ScanResult {
  kind: "folder" | "files";
  root: string | null;
  entries: ScanEntry[];
  total: number;
  convertible: number;
  copyOnly: number;
  bytes: number;
  clashGroups: string[];
}

export interface JobOptions {
  sources: string[];
  target: string | null;
  mode: Mode;
  concurrency: number;
  deleteOriginal: boolean;
  outputLayout: Layout;
  whenLarger: WhenLarger;
  belowFloor: BelowFloor;
  outputFormats: OutputFormat[];
  avifStrategy: AvifStrategy;
  /** WebP 無損的壓縮力度：PNG 的第一組試轉，與未達 40 dB 時改用的無損 */
  webpLossless: LosslessEffort;
  /** 已轉過的格式不再轉 */
  skipConverted: boolean;
}

/** 開始前的預檢摘要（src-tauri/src/job.rs 的 Preflight） */
export interface Preflight {
  convertCount: number;
  convertBytes: number;
  /** 每種格式都已轉過、這次跳過的圖片數 */
  skippedCount: number;
  copyCount: number;
  copyBytes: number;
  formats: OutputFormat[];
  outputCount: number;
  outputRoot: string | null;
  targetExists: boolean;
  overwriteCount: number;
  overwriteSamples: string[];
  clashGroups: string[];
  deleteCount: number;
}

export type Psnr = number | "inf";
export type Status = "ok" | "larger" | "belowFloor" | "failed";

/** 一次試轉的結果摘要（src-tauri/src/job.rs 的 TrialRecord）；失敗時只有 error */
export interface TrialRecord {
  name: string;
  bytes: number | null;
  psnr: Psnr | null;
  tier: number | null;
  error: string | null;
}

export interface FileResult {
  path: string;
  format: OutputFormat;
  status: Status;
  written: boolean;
  origBytes: number;
  outBytes: number | null;
  psnr: Psnr | null;
  tier: number | null;
  trial: string | null;
  outputPath: string | null;
  /** 原圖絕對路徑，供報告比對新舊圖 */
  sourcePath: string;
  /** 原地模式勾了刪除原圖且已刪掉 */
  sourceDeleted: boolean;
  error: string | null;
  /** 這個格式跑過的每組試轉，依執行順序（含未達標改用無損的那次） */
  trials: TrialRecord[];
}

export type ProgressEvent =
  | { kind: "jobStarted"; total: number; skipped: number; copyTotal: number; concurrency: number; outputRoot: string | null }
  | { kind: "copyProgress"; done: number; total: number }
  | { kind: "fileStarted"; path: string }
  | { kind: "trialStarted"; path: string; format: OutputFormat; index: number; total: number; name: string }
  // 一張圖的所有格式處理完才送一次
  | { kind: "fileDone"; path: string; results: FileResult[] }
  | { kind: "jobDone"; canceled: boolean; elapsedMs: number; error: string | null };

export const api = {
  cpuCount: () => invoke<number>("cpu_count"),
  scanSources: (paths: string[]) => invoke<ScanResult>("scan_sources", { paths }),
  preflight: (options: JobOptions) => invoke<Preflight>("preflight", { options }),
  startJob(options: JobOptions, onEvent: (e: ProgressEvent) => void) {
    const channel = new Channel<ProgressEvent>();
    channel.onmessage = onEvent;
    return invoke<number>("start_job", { options, onEvent: channel });
  },
  cancelJob: (id: number) => invoke<void>("cancel_job", { id }),
  saveCsv: (path: string, content: string) => invoke<void>("save_csv", { path, content }),
  /** 原圖或輸出轉成的 PNG，給比對畫面顯示 */
  previewImage: (path: string) => invoke<ArrayBuffer>("preview_image", { path }),
};
