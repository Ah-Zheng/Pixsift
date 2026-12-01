<script setup lang="ts">
import { computed, ref } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { storeToRefs } from "pinia";
import SegmentedControl from "../components/SegmentedControl.vue";
import FolderToggle from "../components/FolderToggle.vue";
import PreflightDialog from "../components/PreflightDialog.vue";
import { useJobStore } from "../stores/job";
import type { Mode, ScanEntry } from "../api/tauri";
import { buildTree, flatten, folderIds, leaves } from "../utils/tree";
import { formatSize } from "../utils/format";
import { shortPath } from "../utils/path";

const store = useJobStore();
const { scan, mode, target, webp, avif, layout, deleteOriginal, concurrency, whenLarger, belowFloor, avifMode, avifMin, avifMax, skipConverted, webpLossless } = storeToRefs(store);

const isFiles = computed(() => scan.value?.kind === "files");
const modeOptions = computed(() => [
  { value: "copy" as Mode, label: "複製到目標" },
  { value: "inPlace" as Mode, label: "原地處理" },
]);
/** 原地處理圖片：輸出一律在各自原圖旁，不支援分格式資料夾 */
const inPlaceFiles = computed(() => isFiles.value && mode.value === "inPlace");
const layoutModel = computed({
  get: () => (inPlaceFiles.value ? "sideBySide" : layout.value),
  set: (v) => (layout.value = v),
});
const modeDesc = computed(
  () =>
    ({
      copy: isFiles.value ? "轉出的檔寫進目標資料夾，原始圖不會變動" : "保留目錄結構，原始資料夾不動",
      inPlace: isFiles.value ? "輸出到各圖片所在的資料夾" : "直接在來源資料夾轉檔",
    })[mode.value],
);

const sourceLabel = computed(() => {
  const s = scan.value;
  if (!s) return "";
  return s.kind === "folder" ? shortPath(s.root) : `${s.entries.length} 張圖片`;
});

async function pickFolder() {
  const dir = await open({ directory: true, multiple: false, title: "選擇來源資料夾" });
  if (typeof dir === "string") await store.setSources([dir]);
}
async function pickImages() {
  const files = await open({ multiple: true, title: "選擇圖片", filters: [{ name: "圖片", extensions: ["png", "jpg", "jpeg"] }] });
  if (Array.isArray(files) && files.length) await store.setSources(files);
}
/** 「輸出結構」範例的開頭：複製模式為目標資料夾名、原地模式為來源資料夾名 */
const layoutRoot = computed(() => {
  const dir = mode.value === "copy" ? target.value.trim() : scan.value?.root ?? "";
  const name = dir.replace(/[\\/]+$/, "").split(/[\\/]/).pop();
  return name ? `${name}/` : mode.value === "copy" ? "目標/" : "來源/";
});

async function pickTarget() {
  const dir = await open({ directory: true, multiple: false, title: "選擇目標資料夾" });
  if (typeof dir === "string") target.value = dir;
}

// ---- 檔案樹 ----
const tree = computed(() => buildTree(scan.value?.entries ?? [], (e) => e.relPath));
const collapsed = ref(new Set<string>());
function toggle(id: string) {
  const next = new Set(collapsed.value);
  next.has(id) ? next.delete(id) : next.add(id);
  collapsed.value = next;
}
const typeLabel = (ext: string) => (ext === "jpeg" ? "JPG" : ext.toUpperCase());
const willProcess = (e: ScanEntry) => e.action === "convert" && !store.isConverted(e);

const rows = computed(() =>
  flatten(tree.value, collapsed.value).map(({ node, depth, open }) => {
    if (node.children) {
      const items = leaves(node);
      const conv = items.filter(willProcess).length;
      const done = items.filter(store.isConverted).length;
      const clash = items.some((e) => e.clash);
      const other = done ? `${done} 張已轉過` : mode.value === "copy" ? "只複製" : "不處理";
      return {
        id: node.id, folder: true, open, absPath: null, name: node.name, indent: depth * 18,
        type: `${items.length} 個檔案`,
        size: formatSize(items.reduce((s, e) => s + e.size, 0)),
        action: conv === 0 ? other : `${conv} 張轉檔${done ? `，${done} 張已轉過` : ""}${clash ? "，含撞名" : ""}`,
        tone: clash ? "clash" : conv === 0 ? "muted" : "",
      };
    }
    const e = node.item!;
    return {
      id: node.id, folder: false, open, absPath: e.absPath, name: node.name, indent: depth * 18 + 20,
      type: typeLabel(e.ext), size: formatSize(e.size),
      action: store.isConverted(e) ? "已轉過，跳過" : !willProcess(e) ? (mode.value === "copy" ? "只複製" : "不處理") : e.clash ? `轉檔（撞名 → ${outName(e.outputBase!)}）` : "轉檔",
      tone: !willProcess(e) ? "muted" : e.clash ? "clash" : "",
    };
  }),
);

const clashNote = computed(() => {
  const s = scan.value;
  if (!s || !s.clashGroups.length) return null;
  // 改名過的輸出會保留原副檔名，例如 icons/close.png
  const renamed = s.entries.find((e) => e.clash && e.outputBase && /\.[^./]+$/.test(e.outputBase.split("/").pop()!));
  const example = renamed && outName(renamed.outputBase!);
  const list = s.clashGroups.slice(0, 3).join("、") + (s.clashGroups.length > 3 ? " 等" : "");
  return `${s.clashGroups.length} 組輸出撞名（${list}）。後者會改名${example ? `，例如 ${example}` : ""}。`;
});

/** 撞名提示用的輸出檔名：取第一個選取的格式（沒選格式時用 webp） */
function outName(base: string) {
  return `${base.split("/").pop()}.${store.formats[0] ?? "webp"}`;
}

const avifDesc = computed(() =>
  avifMode.value === "search"
    ? `品質搜尋 q${avifMin.value}–${avifMax.value}：找 PSNR ≥ 40 的最小檔（約固定參數的 4 倍時間）`
    : "固定參數：PNG q80 s3 4:4:4、JPG q75 s4（編碼較慢）",
);

const trialOrder = "PNG：無損 → 有損 q50–100 二分搜尋 → 近無損 0–80 二分搜尋\nJPG：有損 q50–100 二分搜尋（比原圖大或開啟 40 dB 下限未達標時，再試近無損 0–80 二分搜尋）";
</script>

<template>
  <div class="screen">
    <div class="toolbar">
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" style="color: var(--text-2)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /></svg>
      <span style="color: var(--text-2)">來源</span>
      <code v-if="scan" class="mono chip selectable">{{ sourceLabel }}</code>
      <span v-else style="color: var(--text-2)">尚未選擇</span>
      <button type="button" class="btn" :disabled="store.scanning" @click="pickFolder">{{ scan ? "更換…" : "選擇資料夾…" }}</button>
      <button type="button" class="btn" :disabled="store.scanning" @click="pickImages">選擇圖片…</button>
      <button v-if="scan" type="button" class="btn" @click="store.clearSources()">清除</button>
      <span class="hint">把資料夾或圖片拖進視窗也可以</span>
    </div>

    <main class="main">
      <section aria-label="圖檔清單" class="list">
        <template v-if="scan">
          <div class="list-tools">
            <button type="button" class="btn small" @click="collapsed = new Set()">全部展開</button>
            <button type="button" class="btn small" @click="collapsed = new Set(folderIds(tree))">全部收合</button>
          </div>
          <div class="scroll">
            <table class="t">
              <thead>
                <tr>
                  <th scope="col">檔案</th>
                  <th scope="col">類型</th>
                  <th scope="col" class="num">大小</th>
                  <th scope="col">處理</th>
                  <th v-if="isFiles" scope="col" class="rm-col"><span class="sr-only">移除</span></th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="r in rows" :key="r.id">
                  <td>
                    <div class="name" :style="{ paddingLeft: r.indent + 'px' }">
                      <FolderToggle v-if="r.folder" :name="r.name" :open="r.open" @toggle="toggle(r.id)" />
                      <span v-else class="mono">{{ r.name }}</span>
                    </div>
                  </td>
                  <td style="color: var(--text-2)">{{ r.type }}</td>
                  <td class="num">{{ r.size }}</td>
                  <td :class="'tone-' + r.tone">{{ r.action }}</td>
                  <td v-if="isFiles" class="rm-col">
                    <button v-if="r.absPath" type="button" class="rm" :disabled="store.scanning" :aria-label="`移除 ${r.name}`" title="從清單移除" @click="store.removeFile(r.absPath)">
                      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div v-if="clashNote" role="status" class="clash">{{ clashNote }}</div>
        </template>
        <div v-else class="empty">
          <p v-if="store.scanning">掃描中…</p>
          <template v-else>
            <p class="empty-title">選擇要轉檔的資料夾或圖片</p>
            <p style="color: var(--text-2)">也可以直接把資料夾或圖片拖進視窗</p>
            <div style="display: flex; gap: 8px">
              <button type="button" class="btn primary" style="min-height: 32px; padding: 0 16px" @click="pickFolder">選擇資料夾…</button>
              <button type="button" class="btn" style="min-height: 32px" @click="pickImages">選擇圖片…</button>
            </div>
          </template>
        </div>
        <div v-if="store.scanError" role="alert" class="banner danger" style="margin: 12px 16px">{{ store.scanError }}</div>
      </section>

      <aside aria-label="轉檔選項" class="options">
        <div class="options-scroll">
          <section class="group">
            <h2 class="section-title">處理模式</h2>
            <SegmentedControl v-model="mode" :options="modeOptions" label="處理模式" stretch />
            <p class="desc">{{ modeDesc }}</p>

            <div v-if="mode === 'copy'" class="field">
              <label for="target" class="field-label">目標資料夾</label>
              <div style="display: flex; gap: 6px">
                <input id="target" v-model="target" class="input mono" type="text" style="flex: 1 1 0; min-width: 0" spellcheck="false" />
                <button type="button" class="btn" style="min-height: 30px" @click="pickTarget">選擇…</button>
              </div>
            </div>

            <div v-if="mode === 'inPlace'" role="alert" class="banner danger inplace">
              <strong>{{ isFiles ? "原地模式會直接在圖片旁產生檔案" : "原地模式會直接在來源資料夾產生檔案" }}</strong>
              <label class="check">
                <input v-model="deleteOriginal" type="checkbox" />
                轉檔成功後刪除原始圖（無法復原）
              </label>
            </div>
          </section>

          <section class="group sep">
            <h2 class="section-title" style="margin-bottom: 4px">輸出格式</h2>
            <label class="switch-row">
              <span class="switch-text">
                <span style="font-weight: 600">WebP</span>
                <span class="desc">多組參數試轉，挑最小且畫質達標的</span>
              </span>
              <input v-model="webp" class="sw" type="checkbox" role="switch" />
            </label>
            <label class="switch-row">
              <span class="switch-text">
                <span style="font-weight: 600">AVIF</span>
                <span class="desc">{{ avifDesc }}</span>
              </span>
              <input v-model="avif" class="sw" type="checkbox" role="switch" />
            </label>
            <p v-if="store.noFormat" role="alert" style="font-size: 12px; color: var(--danger)">請至少開啟一種輸出格式</p>
          </section>

          <section class="group sep" style="gap: 6px">
            <h2 class="section-title" style="margin-bottom: 2px">輸出結構</h2>
            <p class="desc" style="margin-bottom: 2px">{{ inPlaceFiles ? "原地處理圖片時一律輸出到原圖旁" : mode === "copy" ? "目標資料夾內的檔案排列方式" : "來源資料夾內的檔案排列方式" }}</p>
            <label class="radio">
              <input v-model="layoutModel" type="radio" name="layout" value="sideBySide" :disabled="inPlaceFiles" />
              <span class="radio-text"><span>與原圖同層</span><span class="mono" style="color: var(--text-2)">{{ layoutRoot }}img/a.webp</span></span>
            </label>
            <label class="radio">
              <input v-model="layoutModel" type="radio" name="layout" value="perFormatFolder" :disabled="inPlaceFiles" />
              <span class="radio-text"><span>依格式分資料夾</span><span class="mono" style="color: var(--text-2)">{{ layoutRoot }}webp/img/a.webp</span></span>
            </label>
          </section>

          <details class="sep" style="padding-top: 12px">
            <summary style="cursor: pointer; font-weight: 600; min-height: 24px">進階設定</summary>
            <div class="advanced">
              <label class="opt-check">
                <input v-model="skipConverted" type="checkbox" />
                <span class="switch-text">
                  <span>跳過已轉過的圖</span>
                  <span class="desc">輸出位置或原圖旁已有同名 WebP／AVIF 的格式不再轉，也不會覆寫；關閉可重新轉檔</span>
                </span>
              </label>
              <label class="field-label col">同時處理張數<input v-model.number="concurrency" class="input" type="number" min="1" max="64" /></label>
              <label class="field-label col">比原圖大時
                <select v-model="whenLarger" class="input" style="padding: 0 6px">
                  <option value="forceOutput">仍輸出新格式</option>
                  <option value="keepOriginal">保留原圖</option>
                </select>
              </label>
              <label class="field-label col">畫質未達 40 dB 時
                <select v-model="belowFloor" class="input" style="padding: 0 6px">
                  <option value="allow">照樣輸出（取畫質最高的一組）</option>
                  <option value="lossless">改用無損（一定 ≥ 40 dB，體積可能變大）</option>
                  <option value="keepOriginal">保留原圖，不輸出</option>
                </select>
              </label>
              <label class="field-label col">WebP 無損壓縮
                <select v-model="webpLossless" class="input" style="padding: 0 6px">
                  <option value="balanced">平衡（-z 6，快約 20 倍）</option>
                  <option value="smallest">最小體積（-z 9，同 cpwebp.sh）</option>
                </select>
                <span class="desc">用在 PNG 的第一組試轉，與未達 40 dB 時改用的無損。最小體積一般只小 1%～2%，漸層或大色塊的截圖可小到一半</span>
              </label>
              <label class="field-label col">WebP 試轉順序<textarea class="input" rows="2" readonly style="padding: 6px 8px; resize: vertical">{{ trialOrder }}</textarea></label>
              <label class="field-label col">AVIF 策略
                <select v-model="avifMode" class="input" style="padding: 0 6px">
                  <option value="fixed">固定參數（同 convert_to_webp.sh）</option>
                  <option value="search">品質搜尋（PSNR ≥ 40 的最小檔）</option>
                </select>
              </label>
              <fieldset v-if="avifMode === 'search'" class="range">
                <legend class="field-label">AVIF 品質範圍</legend>
                <div class="range-row">
                  <label class="field-label col">最低<input v-model.number="avifMin" class="input" type="number" min="0" max="100" step="1" /></label>
                  <span aria-hidden="true" style="padding-top: 18px; color: var(--text-2)">–</span>
                  <label class="field-label col">最高<input v-model.number="avifMax" class="input" type="number" min="0" max="100" step="1" /></label>
                </div>
                <p class="desc">以整數品質二分搜尋，50–95 時每張最多編碼 6 次；速度與色彩取樣沿用固定參數。每一級都達不到 40 dB 時，依「畫質未達 40 dB 時」的設定處理。</p>
                <p v-if="store.avifRangeError" role="alert" style="font-size: 12px; color: var(--danger)">{{ store.avifRangeError }}</p>
              </fieldset>
            </div>
          </details>
        </div>

        <div class="start">
          <button type="button" class="btn primary start-btn" :disabled="!!store.startBlocker" :title="store.startBlocker ?? undefined" @click="store.requestStart()">
            開始轉檔<template v-if="!store.noFormat">（{{ store.formatLabel }}）</template>
          </button>
          <p v-if="store.startBlocker && scan && !store.noFormat" class="desc" style="text-align: center; margin-top: 6px">{{ store.startBlocker }}</p>
        </div>
      </aside>
    </main>

    <footer class="statusbar">
      <template v-if="scan">
        <span>找到 <strong>{{ scan.total }}</strong> 張</span>
        <span>會轉檔 <strong>{{ scan.convertible - store.convertedCount }}</strong></span>
        <span v-if="store.convertedCount">已轉過 <strong>{{ store.convertedCount }}</strong></span>
        <span v-if="scan.copyOnly">{{ mode === "copy" ? "只複製" : "不處理" }} <strong>{{ scan.copyOnly }}</strong></span>
        <span>共 <strong>{{ formatSize(scan.bytes) }}</strong></span>
      </template>
      <span v-else style="color: var(--text-2)">尚未選擇來源</span>
    </footer>

    <PreflightDialog />
  </div>
</template>

<style scoped>
.hint { margin-left: auto; font-size: 12px; color: var(--text-2); }
.main { flex: 1 1 0; min-height: 0; display: flex; flex-wrap: wrap; overflow: auto; }
.list { flex: 999 1 480px; min-width: 0; min-height: 320px; display: flex; flex-direction: column; background: var(--surface); }
.list-tools { flex: none; display: flex; align-items: center; gap: 8px; padding: 6px 16px; background: var(--toolbar); border-bottom: 1px solid var(--line); }
.scroll { flex: 1 1 0; min-height: 0; overflow: auto; }
.name { display: flex; align-items: center; }
.rm-col { width: 36px; padding-left: 0; padding-right: 8px; text-align: right; }
.rm { display: inline-flex; align-items: center; justify-content: center; width: 24px; height: 24px; border: 0; border-radius: 6px; background: none; color: var(--text-2); cursor: pointer; }
.rm:hover:not(:disabled) { background: var(--line); color: var(--danger); }
.rm:disabled { cursor: default; opacity: .4; }
.tone-clash { color: var(--warn); }
.tone-muted { color: var(--text-2); }
.clash { flex: none; padding: 10px 16px; background: var(--warn-bg); border-top: 1px solid var(--warn-line); color: var(--warn-ink); font-size: 12.5px; }
.empty { flex: 1 1 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; padding: 32px; text-align: center; }
.empty-title { font-size: 15px; font-weight: 600; }

.options { flex: 1 1 320px; min-width: 0; min-height: 420px; display: flex; flex-direction: column; background: var(--panel); border-left: 1px solid var(--line); }
.options-scroll { flex: 1 1 0; min-height: 0; overflow: auto; padding: 16px; display: flex; flex-direction: column; gap: 16px; }
.group { display: flex; flex-direction: column; gap: 10px; }
.sep { padding-top: 14px; border-top: 1px solid var(--line-sect); }
.group.sep { gap: 2px; }
.desc { font-size: 12px; color: var(--text-2); }
.field { display: flex; flex-direction: column; gap: 6px; }
.field-label { font-size: 12px; color: var(--text-3); }
.field-label.col { display: flex; flex-direction: column; gap: 4px; }
.inplace { display: flex; flex-direction: column; gap: 6px; }
.inplace strong { color: var(--danger-text); }
.check { display: flex; align-items: flex-start; gap: 8px; color: var(--danger-ink); cursor: pointer; }
.check input { width: 16px; height: 16px; margin: 1px 0 0; accent-color: var(--danger); }
.opt-check { display: flex; align-items: flex-start; gap: 8px; cursor: pointer; }
.opt-check input { width: 16px; height: 16px; margin: 1px 0 0; flex: none; }
.switch-row { display: flex; align-items: center; gap: 12px; min-height: 44px; cursor: pointer; }
.switch-text { flex: 1 1 0; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
.radio { display: flex; align-items: flex-start; gap: 10px; cursor: pointer; }
.radio input { width: 16px; height: 16px; margin: 2px 0 0; accent-color: var(--accent-bar); }
.radio-text { display: flex; flex-direction: column; gap: 1px; }
.range { border: 0; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; min-width: 0; }
.range-row { display: flex; gap: 8px; }
.range-row .col { flex: 1 1 0; min-width: 0; }
.advanced { display: flex; flex-direction: column; gap: 10px; padding-top: 10px; }
.start { flex: none; padding: 12px 16px; background: var(--bar); border-top: 1px solid var(--line); }
.start-btn { width: 100%; min-height: 36px; border-radius: 8px; }
</style>
