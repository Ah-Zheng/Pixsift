import { defineStore } from "pinia";
import { computed, reactive, ref } from "vue";
import { api, type FileResult, type JobOptions, type Layout, type Mode, type AvifStrategy, type BelowFloor, type LosslessEffort, type OutputFormat, type Preflight, type ProgressEvent, type ScanEntry, type ScanResult, type WhenLarger } from "../api/tauri";

export type Step = "setup" | "progress" | "report";

export interface ActiveFile {
  path: string;
  format: OutputFormat | null;
  index: number;
  total: number;
  trial: string | null;
}

function emptyRun() {
  return {
    id: null as number | null,
    total: 0,
    /** 已轉過而整張跳過的張數 */
    skipped: 0,
    copyTotal: 0,
    copyDone: 0,
    concurrency: 0,
    outputRoot: null as string | null,
    active: {} as Record<string, ActiveFile>,
    results: [] as FileResult[],
    /** 已完成的圖片張數（選兩種格式時，results 會是它的兩倍） */
    filesDone: 0,
    startedAt: 0,
    elapsedMs: 0,
    done: false,
    canceled: false,
    cancelling: false,
    error: null as string | null,
  };
}

export const useJobStore = defineStore("job", () => {
  const step = ref<Step>("setup");

  // ---- 設定 ----
  const sources = ref<string[]>([]);
  const scan = ref<ScanResult | null>(null);
  const scanning = ref(false);
  const scanError = ref<string | null>(null);
  const mode = ref<Mode>("copy");
  const target = ref("");
  /** 最近一次自動帶入的目標（來源資料夾-optimized）；目標仍是這個值才算「使用者沒改過」，換來源時才可以覆寫 */
  let autoTarget = "";
  const webp = ref(true);
  const avif = ref(false);
  const layout = ref<Layout>("sideBySide");
  const deleteOriginal = ref(false);
  const concurrency = ref(4);
  const whenLarger = ref<WhenLarger>("forceOutput");
  /** 畫質未達 40 dB 時：預設照樣輸出最佳結果（不強制 ≥ 40 dB），也可改選改用無損或保留原圖 */
  const belowFloor = ref<BelowFloor>("allow");
  const avifMode = ref<AvifStrategy["kind"]>("fixed");
  /** 品質搜尋的範圍，預設 50 到 95（整數品質二分，每張最多編碼 6 次） */
  const avifMin = ref(50);
  const avifMax = ref(95);
  const skipConverted = ref(true);
  /** WebP 無損預設平衡（-z 6）：比 -z 9 快約 20 倍，體積一般只大 1%～2% */
  const webpLossless = ref<LosslessEffort>("balanced");

  api.cpuCount().then((n) => (concurrency.value = n)).catch(() => {});

  /** 只採用最後一次掃描的結果：掃描中又拖入別的來源時，先送出的請求可能較晚回來 */
  let scanSeq = 0;

  async function setSources(paths: string[]) {
    if (!paths.length) return;
    const seq = ++scanSeq;
    scanning.value = true;
    scanError.value = null;
    try {
      const result = await api.scanSources(paths);
      if (seq !== scanSeq) return;
      sources.value = paths;
      scan.value = result;
      // 只在目標空白或仍是上次自動帶入的值時改成新來源的建議值；使用者自己選或輸入的目標一律保留。
      // 選圖片沒有建議值，前一個資料夾帶入的目標要清掉，免得輸出到舊來源旁
      const userSet = target.value.trim() !== "" && target.value !== autoTarget;
      if (!userSet) target.value = autoTarget = result.kind === "folder" && result.root ? `${result.root}-optimized` : "";
    } catch (e) {
      if (seq === scanSeq) scanError.value = String(e);
    } finally {
      if (seq === scanSeq) scanning.value = false;
    }
  }

  /** 清掉目前的來源，回到「尚未選擇」；掃描中的結果也一併作廢 */
  function clearSources() {
    scanSeq++;
    scanning.value = false;
    scanError.value = null;
    sources.value = [];
    scan.value = null;
    if (target.value === autoTarget) target.value = autoTarget = "";
  }

  /** 來源是圖片時：從清單移除一張圖並重新掃描（撞名要重算）；移光就清除來源 */
  async function removeFile(absPath: string) {
    if (scan.value?.kind !== "files" || scanning.value) return;
    // 用掃描結果而非 sources：sources 可能含被略過的非 PNG／JPG，只剩它們時重掃會報錯
    const rest = scan.value.entries.map((e) => e.absPath).filter((p) => p !== absPath);
    if (rest.length) await setSources(rest);
    else clearSources();
  }

  const formats = computed<OutputFormat[]>(() => [webp.value && "webp", avif.value && "avif"].filter((f): f is OutputFormat => !!f));
  const noFormat = computed(() => formats.value.length === 0);
  /** 原圖旁已有每種選取格式的輸出、會整張跳過（複製到目標時，目標裡已有的要到預檢才算得出來） */
  const isConverted = (e: ScanEntry) =>
    skipConverted.value && e.action === "convert" && formats.value.length > 0 && formats.value.every((f) => e.existingOutputs.includes(f));
  const convertedCount = computed(() => scan.value?.entries.filter(isConverted).length ?? 0);
  const formatLabel = computed(() => [webp.value && "WebP", avif.value && "AVIF"].filter(Boolean).join(" + "));
  const avifRangeError = computed<string | null>(() => {
    if (!avif.value || avifMode.value !== "search") return null;
    const [lo, hi] = [avifMin.value, avifMax.value];
    if (![lo, hi].every((q) => Number.isInteger(q) && q >= 0 && q <= 100)) return "AVIF 品質需為 0 到 100 的整數";
    if (lo > hi) return "AVIF 最低品質不可大於最高品質";
    return null;
  });
  const startBlocker = computed<string | null>(() => {
    if (!scan.value) return "請先選擇來源";
    if (scan.value.convertible === 0) return "沒有可轉檔的圖片";
    if (noFormat.value) return "請至少開啟一種輸出格式";
    if (convertedCount.value === scan.value.convertible) return "圖片都已轉過；要重新轉請關閉「跳過已轉過的圖」";
    if (avifRangeError.value) return avifRangeError.value;
    if (mode.value === "copy" && !target.value.trim()) return "請選擇目標資料夾";
    return null;
  });

  // ---- 執行 ----
  const run = reactive(emptyRun());

  function onEvent(e: ProgressEvent) {
    switch (e.kind) {
      case "jobStarted":
        Object.assign(run, { total: e.total, skipped: e.skipped, copyTotal: e.copyTotal, concurrency: e.concurrency, outputRoot: e.outputRoot });
        break;
      case "copyProgress":
        run.copyDone = e.done;
        break;
      case "fileStarted":
        run.active[e.path] = { path: e.path, format: null, index: 0, total: 0, trial: null };
        break;
      case "trialStarted":
        run.active[e.path] = { path: e.path, format: e.format, index: e.index, total: e.total, trial: e.name };
        break;
      case "fileDone":
        delete run.active[e.path];
        run.results.push(...e.results);
        run.filesDone++;
        break;
      case "jobDone":
        Object.assign(run, { done: true, canceled: e.canceled, elapsedMs: e.elapsedMs, error: e.error, active: {} });
        if (!e.canceled && !e.error) step.value = "report";
        break;
    }
  }

  // ---- 預檢 ----
  /** 預檢對話框：opened 時顯示；result 與 error 擇一 */
  const preflight = reactive({ opened: false, checking: false, result: null as Preflight | null, error: null as string | null });

  function jobOptions(): JobOptions {
    return {
      sources: sources.value,
      target: mode.value === "copy" ? target.value.trim() : null,
      mode: mode.value,
      concurrency: Math.max(1, Math.floor(concurrency.value || 1)),
      deleteOriginal: mode.value === "inPlace" && deleteOriginal.value,
      outputLayout: layout.value,
      whenLarger: whenLarger.value,
      belowFloor: belowFloor.value,
      outputFormats: formats.value,
      avifStrategy: avifMode.value === "search" ? { kind: "search", minQuality: avifMin.value, maxQuality: avifMax.value } : { kind: "fixed" },
      webpLossless: webpLossless.value,
      skipConverted: skipConverted.value,
    };
  }

  /** 按「開始轉檔」：先預檢，在對話框確認後才真的開始。 */
  async function requestStart() {
    if (startBlocker.value || preflight.checking) return;
    Object.assign(preflight, { opened: true, checking: true, result: null, error: null });
    try {
      preflight.result = await api.preflight(jobOptions());
    } catch (e) {
      preflight.error = String(e);
    } finally {
      preflight.checking = false;
    }
  }

  function closePreflight() {
    Object.assign(preflight, { opened: false, checking: false, result: null, error: null });
  }

  async function start() {
    // 對話框關閉前連點，不能開出第二個工作
    if (startBlocker.value || (step.value === "progress" && !run.done)) return;
    closePreflight();
    Object.assign(run, emptyRun(), { startedAt: Date.now() });
    const options = jobOptions();
    step.value = "progress";
    try {
      run.id = await api.startJob(options, onEvent);
      // 還沒拿到 id 就按了取消：現在補送
      if (run.cancelling && !run.done) await sendCancel(run.id);
    } catch (e) {
      Object.assign(run, { done: true, error: String(e) });
    }
  }

  async function sendCancel(id: number) {
    try {
      await api.cancelJob(id);
    } catch {
      run.cancelling = false; // 讓使用者可以再按一次
    }
  }

  async function cancel() {
    if (run.done || run.cancelling) return;
    run.cancelling = true;
    if (run.id !== null) await sendCancel(run.id);
  }

  /** 再轉一批：回設定頁並清掉來源，其他設定保留。 */
  function restart() {
    Object.assign(run, emptyRun());
    clearSources();
    step.value = "setup";
  }

  return {
    step, sources, scan, scanning, scanError, mode, target, webp, avif, layout, deleteOriginal, concurrency, whenLarger, belowFloor,
    avifMode, avifMin, avifMax, avifRangeError, skipConverted, webpLossless,
    formats, isConverted, convertedCount, noFormat, formatLabel, startBlocker, run, preflight,
    setSources, clearSources, removeFile, requestStart, closePreflight, start, cancel, restart,
  };
});
