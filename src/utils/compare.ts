// 報告「比對」：把逐檔結果整理成可以比對的圖片清單
import type { FileResult, OutputFormat, Psnr } from "../api/tauri";
import { formatName } from "./format";

export type SideKey = "orig" | OutputFormat;

export interface CompareSide {
  key: SideKey;
  name: string;
  /** 要預覽的檔案絕對路徑 */
  path: string;
  bytes: number;
  psnr: Psnr | null;
  trial: string | null;
}

export interface CompareItem {
  path: string;
  origBytes: number;
  /** 原圖（還在的話）排第一，接著 WebP、AVIF */
  sides: CompareSide[];
}

const FORMATS: OutputFormat[] = ["webp", "avif"];

/** 依傳入順序（報告目前的排序）列出每張圖，同一張圖只出現一次 */
export function buildCompareItems(results: FileResult[]): CompareItem[] {
  const groups = new Map<string, FileResult[]>();
  for (const r of results) groups.set(r.path, [...(groups.get(r.path) ?? []), r]);
  return [...groups.values()].map((rs) => {
    const first = rs[0];
    const sides: CompareSide[] = [];
    if (!rs.some((r) => r.sourceDeleted))
      sides.push({ key: "orig", name: "原圖", path: first.sourcePath, bytes: first.origBytes, psnr: null, trial: null });
    for (const f of FORMATS) {
      const r = rs.find((x) => x.format === f && x.written && x.outputPath && x.outBytes !== null);
      if (r) sides.push({ key: f, name: formatName(f), path: r.outputPath!, bytes: r.outBytes!, psnr: r.psnr, trial: r.trial });
    }
    return { path: first.path, origBytes: first.origBytes, sides };
  });
}

/** 可以比的組合：原圖對每種輸出，兩種輸出都有時再加 WebP 對 AVIF */
export function pairsOf(item: CompareItem): [CompareSide, CompareSide][] {
  const orig = item.sides.find((s) => s.key === "orig");
  const outs = item.sides.filter((s) => s.key !== "orig");
  const pairs: [CompareSide, CompareSide][] = orig ? outs.map((o) => [orig, o]) : [];
  if (outs.length === 2) pairs.push([outs[0], outs[1]]);
  return pairs;
}

export const pairId = (p: [CompareSide, CompareSide]) => `${p[0].key}-${p[1].key}`;

/** 報告某一列的「比對」：失敗的列不顯示（null），看不了的列附上原因 */
export function rowCompare(r: FileResult, item: CompareItem | undefined): { enabled: boolean; reason: string } | null {
  if (r.status === "failed") return null;
  if (!r.written) return { enabled: false, reason: r.status === "belowFloor" ? "畫質未達 40 dB，沒有寫出" : "輸出比原圖大，沒有寫出" };
  if (!item || !pairsOf(item).length) return { enabled: false, reason: "原圖已刪除，沒有可以對照的圖" };
  return { enabled: true, reason: "" };
}
