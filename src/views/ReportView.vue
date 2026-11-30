<script setup lang="ts">
import { computed, nextTick, ref } from "vue";
import { save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import SegmentedControl from "../components/SegmentedControl.vue";
import FolderToggle from "../components/FolderToggle.vue";
import CompareViewer from "../components/CompareViewer.vue";
import { useJobStore } from "../stores/job";
import { api, type FileResult, type OutputFormat, type Status } from "../api/tauri";
import { buildTree, flatten, folderIds, leaves, type TreeNode } from "../utils/tree";
import { buildCompareItems, pairsOf, rowCompare, type CompareItem } from "../utils/compare";
import { formatDuration, formatName, formatSize, qualityLabel, savedPct, toCsv, trialLabel, trialVerdict } from "../utils/format";

const store = useJobStore();
const run = store.run;
const results = computed(() =>
  [...run.results].sort((a, b) => a.path.localeCompare(b.path) || a.format.localeCompare(b.format)),
);
const imageCount = computed(() => new Set(results.value.map((r) => r.path)).size);

const count = (s: Status) => results.value.filter((r) => r.status === s).length;
const written = computed(() => results.value.filter((r) => r.written && r.outBytes !== null));

// 總計分格式算：同一張原圖的 WebP 與 AVIF 不能相加
const ORDER: OutputFormat[] = ["webp", "avif"];
const totals = computed(() => {
  const list = ORDER.filter((f) => results.value.some((r) => r.format === f)).map((f) => {
    const w = written.value.filter((r) => r.format === f);
    const orig = w.reduce((s, r) => s + r.origBytes, 0);
    const out = w.reduce((s, r) => s + (r.outBytes ?? 0), 0);
    return { format: f, orig, out, pct: savedPct(orig, out) };
  });
  // 以原始與各輸出中最大者為基準，輸出變大時長條才會比原始長
  const scale = Math.max(0, ...list.flatMap((t) => [t.orig, t.out]));
  return list.map((t) => ({ ...t, grew: t.out > t.orig, barW: scale ? (t.out / scale) * 100 : 0 }));
});
const origTotal = computed(() => Math.max(0, ...totals.value.map((t) => t.orig)));
const origBarW = computed(() => {
  const scale = Math.max(origTotal.value, ...totals.value.map((t) => t.out));
  return scale ? (origTotal.value / scale) * 100 : 100;
});

// 同一張圖有兩種格式的輸出大小時，標出較小的那份（一樣大就不標）
const smaller = computed(() => {
  const groups = new Map<string, FileResult[]>();
  for (const r of results.value) if (r.outBytes !== null) groups.set(r.path, [...(groups.get(r.path) ?? []), r]);
  const marked = new Set<FileResult>();
  for (const g of groups.values()) {
    if (g.length < 2) continue;
    const min = Math.min(...g.map((r) => r.outBytes!));
    const best = g.filter((r) => r.outBytes === min);
    if (best.length === 1) marked.add(best[0]);
  }
  return marked;
});

type Filter = "all" | Status;
const filter = ref<Filter>("all");
const view = ref<"flat" | "tree">("flat");
const filters = computed(() => [
  { value: "all" as Filter, label: `全部 ${results.value.length}` },
  { value: "ok" as Filter, label: `成功 ${count("ok")}` },
  { value: "larger" as Filter, label: `體積變大 ${count("larger")}` },
  ...(count("belowFloor") ? [{ value: "belowFloor" as Filter, label: `未達 40 dB ${count("belowFloor")}` }] : []),
  { value: "failed" as Filter, label: `失敗 ${count("failed")}` },
]);
const views = [
  { value: "flat" as const, label: "平面" },
  { value: "tree" as const, label: "依資料夾" },
];
const shown = computed(() => results.value.filter((r) => filter.value === "all" || r.status === filter.value));

// 點表頭排序：升冪 → 降冪 → 回到預設（依路徑）。沒有值的列（失敗、未產出）不論方向都排最後。
type SortKey = "path" | "format" | "orig" | "out" | "saved" | "pct" | "quality" | "trial" | "status";
const columns: { key: SortKey; label: string; num?: boolean }[] = [
  { key: "path", label: "圖片路徑" },
  { key: "format", label: "格式" },
  { key: "orig", label: "原始", num: true },
  { key: "out", label: "輸出", num: true },
  { key: "saved", label: "減少", num: true },
  { key: "pct", label: "壓縮率", num: true },
  { key: "quality", label: "畫質" },
  { key: "trial", label: "採用參數" },
  { key: "status", label: "狀態" },
];
const sortKey = ref<SortKey | null>(null);
const sortDir = ref<"asc" | "desc">("asc");
function sortBy(key: SortKey) {
  if (sortKey.value !== key) [sortKey.value, sortDir.value] = [key, "asc"];
  else if (sortDir.value === "asc") sortDir.value = "desc";
  else sortKey.value = null;
}
function ariaSort(key: SortKey) {
  return sortKey.value !== key ? "none" : sortDir.value === "asc" ? "ascending" : "descending";
}
const STATUS_RANK: Record<Status, number> = { ok: 0, larger: 1, belowFloor: 2, failed: 3 };
const sortValue: Record<SortKey, (r: FileResult) => string | number | null> = {
  path: (r) => r.path,
  format: (r) => formatName(r.format),
  orig: (r) => r.origBytes,
  out: (r) => r.outBytes,
  saved: (r) => (r.outBytes === null ? null : r.origBytes - r.outBytes),
  pct: (r) => (r.outBytes === null ? null : savedPct(r.origBytes, r.outBytes)),
  quality: (r) => (r.psnr === null ? null : r.psnr === "inf" ? Infinity : r.psnr),
  trial: (r) => r.trial,
  status: (r) => STATUS_RANK[r.status],
};
function compare(a: FileResult, b: FileResult) {
  const get = sortValue[sortKey.value!];
  const x = get(a), y = get(b);
  if (x === null || y === null) return x === y ? 0 : x === null ? 1 : -1;
  const c = typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true });
  return sortDir.value === "asc" ? c : -c;
}
// Array.sort 是穩定排序，值相同時維持預設的路徑順序
const sorted = computed(() => (sortKey.value ? [...shown.value].sort(compare) : shown.value));
// 依資料夾檢視時，資料夾維持名稱順序排在前面，只排每層裡的檔案
function sortFiles(nodes: TreeNode<FileResult>[]) {
  const dirs = nodes.filter((n) => n.children);
  dirs.forEach((n) => sortFiles(n.children!));
  if (!sortKey.value) return;
  const files = nodes.filter((n) => !n.children).sort((a, b) => compare(a.item!, b.item!));
  nodes.splice(0, nodes.length, ...dirs, ...files);
}

function fileRow(r: FileResult, name: string, indent: number) {
  const has = r.outBytes !== null;
  const p = has ? savedPct(r.origBytes, r.outBytes!) : 0;
  return {
    key: `${r.path}:${r.format}`, folder: false as const, open: false, name, indent, count: "", result: r,
    fmt: formatName(r.format), smaller: smaller.value.has(r),
    orig: formatSize(r.origBytes),
    out: has ? formatSize(r.outBytes!) + (r.written ? "" : "（未寫出）") : "—",
    saved: has ? formatSize(r.origBytes - r.outBytes!) : "—",
    pct: has ? `${p.toFixed(1)}%` : "—",
    barW: r.status === "ok" ? Math.max(0, Math.min(100, p)) : null,
    quality: qualityLabel(r.psnr), trial: trialLabel(r.trial),
    status: r.status, note: "", noteTone: "",
    compare: rowCompare(r, compareByPath.value.get(r.path)),
  };
}

const tree = computed(() => {
  const t = buildTree(shown.value, (r) => r.path);
  sortFiles(t);
  return t;
});
const collapsed = ref(new Set<string>());
function toggle(id: string) {
  const next = new Set(collapsed.value);
  next.has(id) ? next.delete(id) : next.add(id);
  collapsed.value = next;
}

const rows = computed(() => {
  if (view.value === "flat") return sorted.value.map((r) => fileRow(r, r.path, 0));
  return flatten(tree.value, collapsed.value).map(({ node, depth, open }) => {
    if (!node.children) return fileRow(node.item!, node.name, depth * 18 + 20);
    const ls = leaves(node);
    const nFailed = ls.filter((r) => r.status === "failed").length;
    const nLarger = ls.filter((r) => r.status === "larger").length;
    const nBelow = ls.filter((r) => r.status === "belowFloor").length;
    const parts = [nFailed && `${nFailed} 失敗`, nLarger && `${nLarger} 體積變大`, nBelow && `${nBelow} 未達 40 dB`].filter(Boolean);
    // 輸出、減少、壓縮率只在單一格式時加總；兩種格式時改在備註分別列出壓縮率，避免同一張原圖算兩次
    const per = totals.value.map((t) => {
      const w = ls.filter((r) => r.format === t.format && r.written && r.outBytes !== null);
      const o = w.reduce((s, r) => s + r.origBytes, 0);
      const u = w.reduce((s, r) => s + (r.outBytes ?? 0), 0);
      return { format: t.format, o, u, p: savedPct(o, u) };
    });
    const single = per.length === 1 ? per[0] : null;
    const origAll = new Map(ls.map((r) => [r.path, r.origBytes]));
    const o = [...origAll.values()].reduce((s, b) => s + b, 0);
    if (!single) parts.push(...per.filter((x) => x.o).map((x) => `${formatName(x.format)} ${x.p.toFixed(1)}%`));
    const hasOut = !!single?.o;
    return {
      key: "dir:" + node.id, folder: true as const, open, name: node.name, indent: depth * 18, count: `${origAll.size} 張`, id: node.id,
      result: null, fmt: "", smaller: false, orig: formatSize(o),
      out: hasOut ? formatSize(single!.u) : "—", saved: hasOut ? formatSize(single!.o - single!.u) : "—",
      pct: hasOut ? `${single!.p.toFixed(1)}%` : "—", barW: hasOut && single!.p > 0 ? Math.min(100, single!.p) : null, quality: "", trial: "",
      status: null, compare: null, note: parts.length ? parts.join("、") : "全部成功",
      noteTone: nFailed ? "var(--danger)" : nLarger || nBelow ? "var(--warn)" : "var(--ok)",
    };
  });
});

// 比對新舊圖：清單照報告目前顯示的順序（篩選、排序、收合都算），只放看得了的圖
const compareByPath = computed(() => new Map(buildCompareItems(results.value).map((it) => [it.path, it])));
const viewer = ref<{ items: CompareItem[]; index: number; format: FileResult["format"] } | null>(null);
let compareTrigger: HTMLElement | null = null;
function openCompare(r: FileResult, e: Event) {
  if (!rowCompare(r, compareByPath.value.get(r.path))?.enabled) return;
  const visible = rows.value.flatMap((x) => (x.result ? [x.result] : []));
  const items = buildCompareItems(visible).filter((it) => pairsOf(it).length);
  const index = items.findIndex((it) => it.path === r.path);
  if (index < 0) return;
  compareTrigger = (e.currentTarget as HTMLElement | null)?.closest("tr")?.querySelector<HTMLElement>(".cmp-btn") ?? null;
  viewer.value = { items, index, format: r.format };
}
async function closeCompare() {
  viewer.value = null;
  await nextTick();
  compareTrigger?.focus();
}

// 展開試轉明細：記在列的 key（路徑＋格式），換篩選、排序後仍保持展開
const expanded = ref(new Set<string>());
function toggleTrials(key: string) {
  const next = new Set(expanded.value);
  next.has(key) ? next.delete(key) : next.add(key);
  expanded.value = next;
}
function trialRows(r: FileResult) {
  return r.trials.map((t, i) => ({
    key: `${i}:${t.name}`,
    label: trialLabel(t.name),
    size: t.bytes === null ? "—" : formatSize(t.bytes),
    ratio: t.bytes === null || !r.origBytes ? "—" : `${((t.bytes / r.origBytes) * 100).toFixed(0)}%`,
    quality: qualityLabel(t.psnr),
    ...trialVerdict(t, r),
  }));
}

const statusText: Record<Status, string> = { ok: "成功", larger: "體積變大", belowFloor: "未達 40 dB", failed: "失敗" };
const exportError = ref<string | null>(null);

async function exportCsv() {
  exportError.value = null;
  const path = await save({ defaultPath: "cpwebp-report.csv", filters: [{ name: "CSV", extensions: ["csv"] }] });
  if (!path) return;
  try {
    await api.saveCsv(path, toCsv(results.value));
  } catch (e) {
    exportError.value = String(e);
  }
}

async function reveal(path: string | null) {
  if (path) await revealItemInDir(path).catch((e) => (exportError.value = String(e)));
}
const revealTarget = computed(() => written.value[0]?.outputPath ?? run.outputRoot);
</script>

<template>
  <CompareViewer v-if="viewer" :items="viewer.items" :index="viewer.index" :format="viewer.format" @close="closeCompare" />
  <div v-show="!viewer" class="screen">
    <div class="toolbar" style="gap: 8px 16px">
      <h1 style="font-size: 15px; font-weight: 600">{{ run.canceled ? "已取消" : "轉檔完成" }}</h1>
      <span style="font-size: 12px; color: var(--text-2)">
        {{ run.canceled ? `完成 ${imageCount} / ${run.total} 張` : `共 ${imageCount} 張` }}<template v-if="totals.length > 1">（{{ results.length }} 個輸出）</template>，耗時 {{ formatDuration(run.elapsedMs) }}
      </span>
      <div class="actions">
        <button type="button" class="btn" style="min-height: 30px" :disabled="!revealTarget" @click="reveal(revealTarget)">在 Finder 顯示</button>
        <button type="button" class="btn" style="min-height: 30px" :disabled="!results.length" @click="exportCsv">匯出 CSV</button>
        <button type="button" class="btn primary" style="min-height: 30px; padding: 0 14px" @click="store.restart()">再轉一批</button>
      </div>
    </div>
    <div v-if="exportError" role="alert" class="banner danger" style="margin: 8px 16px 0">{{ exportError }}</div>

    <section aria-label="總計" class="summary">
      <div class="totals">
        <div class="saved-list">
          <div v-for="t in totals" :key="t.format" class="saved" :class="{ grew: t.grew }">
            <span style="color: var(--text-2)">{{ totals.length > 1 ? `${formatName(t.format)} ` : "共" }}{{ t.grew ? "增加" : "省下" }}</span>
            <span class="big">{{ formatSize(Math.abs(t.orig - t.out)) }}</span>
            <span class="big-pct">{{ t.grew ? "+" : "" }}{{ Math.abs(t.pct).toFixed(1) }}%</span>
          </div>
        </div>
        <div class="bars">
          <div class="bar-row">
            <span class="bar-label">原始</span>
            <div style="flex: 1 1 0; min-width: 0">
              <div class="bar orig" :style="{ width: origBarW + '%' }">{{ formatSize(origTotal) }}</div>
            </div>
          </div>
          <div v-for="t in totals" :key="t.format" class="bar-row">
            <span class="bar-label">{{ totals.length > 1 ? formatName(t.format) : "輸出" }}</span>
            <div style="flex: 1 1 0; min-width: 0">
              <div class="bar out" :class="{ grew: t.grew }" :style="{ width: t.barW + '%' }">{{ formatSize(t.out) }}</div>
            </div>
          </div>
        </div>
      </div>
      <dl class="counts">
        <div><dt>成功</dt><dd>{{ count("ok") }}</dd></div>
        <div><dt>體積變大</dt><dd style="color: var(--warn)">{{ count("larger") }}</dd></div>
        <div v-if="count('belowFloor')"><dt>未達 40 dB</dt><dd style="color: var(--warn)">{{ count("belowFloor") }}</dd></div>
        <div><dt>失敗</dt><dd style="color: var(--danger)">{{ count("failed") }}</dd></div>
        <div v-if="run.skipped"><dt>已轉過跳過</dt><dd>{{ run.skipped }}</dd></div>
      </dl>
    </section>

    <section aria-label="逐檔結果" class="results">
      <div class="results-tools">
        <SegmentedControl v-model="filter" :options="filters" label="依狀態篩選" />
        <div v-if="view === 'tree'" style="display: flex; gap: 8px">
          <button type="button" class="btn small" @click="collapsed = new Set()">全部展開</button>
          <button type="button" class="btn small" @click="collapsed = new Set(folderIds(tree))">全部收合</button>
        </div>
        <SegmentedControl v-model="view" :options="views" label="檢視方式" style="margin-left: auto" />
      </div>
      <div class="scroll">
        <table class="t" style="min-width: 1040px">
          <thead>
            <tr>
              <th v-for="c in columns" :key="c.key" scope="col" :class="{ num: c.num }" :aria-sort="ariaSort(c.key)">
                <button type="button" class="sort" :class="{ active: sortKey === c.key }" @click="sortBy(c.key)">
                  {{ c.label }}<span aria-hidden="true" class="arrow">{{ sortKey !== c.key ? "↕" : sortDir === "asc" ? "↑" : "↓" }}</span>
                </button>
              </th>
              <th scope="col"><span class="sr-only">比對</span></th>
            </tr>
          </thead>
          <tbody>
            <template v-for="r in rows" :key="r.key">
            <tr @dblclick="r.result && openCompare(r.result, $event)">
              <td>
                <div class="name" :style="{ paddingLeft: r.indent + 'px' }">
                  <FolderToggle v-if="r.folder" :name="r.name" :open="r.open" :count="r.count" @toggle="toggle(r.id!)" />
                  <button v-else-if="r.result?.outputPath" type="button" class="file-link mono" title="在 Finder 顯示輸出檔" @click="reveal(r.result.outputPath)">{{ r.name }}</button>
                  <span v-else class="mono">{{ r.name }}</span>
                </div>
              </td>
              <td>{{ r.fmt }}<span v-if="r.smaller" class="smaller">較小</span></td>
              <td class="num">{{ r.orig }}</td>
              <td class="num">{{ r.out }}</td>
              <td class="num">{{ r.saved }}</td>
              <td>
                <div class="pct-cell">
                  <span v-if="r.barW !== null" aria-hidden="true" class="mini"><span :style="{ width: r.barW + '%' }"></span></span>
                  <span style="min-width: 44px; text-align: right">{{ r.pct }}</span>
                </div>
              </td>
              <td>{{ r.quality }}</td>
              <td style="color: var(--text-3)">
                <button
                  v-if="r.result?.trials.length"
                  type="button"
                  class="trial-toggle"
                  :aria-expanded="expanded.has(r.key)"
                  :aria-controls="'trials-' + r.key"
                  :title="expanded.has(r.key) ? '收起試轉明細' : '查看每組試轉的體積與畫質'"
                  @click="toggleTrials(r.key)"
                  @dblclick.stop
                >
                  <svg class="caret" :class="{ open: expanded.has(r.key) }" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>{{ r.trial }}<span class="n">試 {{ r.result.trials.length }} 組</span>
                </button>
                <template v-else>{{ r.trial }}</template>
              </td>
              <td>
                <span v-if="r.status" class="pill" :class="r.status" :title="r.result?.error ?? undefined">{{ statusText[r.status] }}</span>
                <span v-if="r.status === 'failed' && r.result?.error" class="err">{{ r.result.error }}</span>
                <span v-if="r.folder" :style="{ color: r.noteTone }">{{ r.note }}</span>
              </td>
              <td>
                <template v-if="r.compare">
                  <button
                    type="button"
                    class="btn small cmp-btn"
                    :disabled="!r.compare.enabled"
                    :title="r.compare.enabled ? '在同一個畫面比對原圖與輸出' : r.compare.reason"
                    @click="openCompare(r.result!, $event)"
                  >
                    <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path d="M1 8s2.6-5 7-5 7 5 7 5-2.6 5-7 5-7-5-7-5z" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M8 3v10" stroke="currentColor" stroke-width="1.4" /></svg>比對
                  </button>
                  <span v-if="!r.compare.enabled" class="why">{{ r.compare.reason }}</span>
                </template>
              </td>
            </tr>
            <tr v-if="r.result && expanded.has(r.key)" :id="'trials-' + r.key" class="trial-detail">
              <td :colspan="columns.length + 1">
                <div class="trials" :style="{ marginLeft: r.indent + 'px' }" role="table" :aria-label="`${r.name} ${r.fmt} 的試轉明細`">
                  <div role="row" class="th">
                    <span role="columnheader">參數</span><span role="columnheader" class="num">體積</span><span role="columnheader" class="num">原圖的</span><span role="columnheader">畫質</span><span role="columnheader">結果</span>
                  </div>
                  <div v-for="t in trialRows(r.result)" :key="t.key" role="row" :class="['tr', t.tone]">
                    <span role="cell">{{ t.label }}</span><span role="cell" class="num">{{ t.size }}</span><span role="cell" class="num">{{ t.ratio }}</span><span role="cell">{{ t.quality }}</span><span role="cell" class="verdict">{{ t.text }}</span>
                  </div>
                </div>
              </td>
            </tr>
            </template>
          </tbody>
        </table>
        <p v-if="!shown.length" style="padding: 24px 0; text-align: center; color: var(--text-2)">這個狀態沒有檔案</p>
      </div>
    </section>

    <footer class="statusbar">
      <span>顯示 <strong>{{ shown.length }}</strong> 筆</span>
      <span v-if="run.outputRoot" class="mono" style="margin-left: auto; color: var(--text-2)">輸出：{{ run.outputRoot }}</span>
    </footer>
  </div>
</template>

<style scoped>
.actions { margin-left: auto; display: flex; flex-wrap: wrap; gap: 8px; }
.summary { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: 16px 48px; padding: 18px 20px; background: var(--surface); border-bottom: 1px solid var(--line); }
.totals { flex: 1 1 420px; min-width: 0; display: flex; flex-direction: column; gap: 10px; }
.saved-list { display: flex; flex-wrap: wrap; gap: 4px 32px; }
.saved { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 10px; }
.big { font-size: 28px; font-weight: 600; color: var(--accent-text); line-height: 1.1; }
.big-pct { font-size: 15px; font-weight: 600; color: var(--accent-text); }
.bars { display: flex; flex-direction: column; gap: 6px; }
.bar-row { display: flex; align-items: center; gap: 10px; }
.bar-label { flex: none; width: 36px; font-size: 12px; color: var(--text-2); }
.bar { height: 22px; border-radius: 4px; display: flex; align-items: center; padding: 0 8px; font-size: 12px; font-weight: 600; }
.bar.orig { min-width: 72px; background: var(--track); justify-content: flex-end; }
.bar.out { min-width: 72px; justify-content: flex-end; background: var(--accent); color: var(--on-accent); }
.bar.out.grew { background: var(--warn-chip-bg); color: var(--warn-chip); box-shadow: inset 0 0 0 1px var(--warn-line); }
.saved.grew .big, .saved.grew .big-pct { color: var(--warn); }
.counts { flex: 0 1 220px; display: flex; flex-direction: column; gap: 4px; }
.counts > div { display: flex; justify-content: space-between; gap: 16px; }
.counts dt { color: var(--text-2); }
.counts dd { font-weight: 600; }
.results { flex: 1 1 0; min-height: 0; display: flex; flex-direction: column; background: var(--surface); }
.results-tools { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: 8px 16px; padding: 10px 16px; }
.scroll { flex: 1 1 0; min-height: 0; overflow: auto; border-top: 1px solid var(--line); }
.name { display: flex; align-items: center; }
.file-link { border: 0; background: none; padding: 0; cursor: pointer; text-align: left; }
.file-link:hover { color: var(--accent-ink); text-decoration: underline; }
.pct-cell { display: flex; align-items: center; justify-content: flex-end; gap: 8px; }
.mini { display: inline-block; width: 56px; height: 6px; border-radius: 3px; background: var(--track); overflow: hidden; }
.mini > span { display: block; height: 100%; background: var(--accent-bar); }
.smaller { margin-left: 6px; font-size: 11.5px; color: var(--ok); }
.sort { display: inline-flex; align-items: center; gap: 4px; border: 0; background: none; padding: 0; font: inherit; color: inherit; cursor: pointer; white-space: nowrap; }
.sort:hover, .sort.active { color: var(--text); }
.sort .arrow { font-size: 11px; opacity: .35; }
.sort:hover .arrow { opacity: .7; }
.sort.active .arrow { opacity: 1; color: var(--accent-ink); }
.cmp-btn { display: inline-flex; align-items: center; gap: 6px; }
.why { margin-left: 8px; font-size: 12px; color: var(--text-2); }
.err { margin-left: 8px; color: var(--danger-text); font-size: 12px; }
.trial-toggle { display: inline-flex; align-items: center; gap: 6px; border: 0; background: none; padding: 0; font: inherit; color: inherit; cursor: pointer; }
.trial-toggle:hover { color: var(--text); }
.trial-toggle .n { font-size: 11.5px; color: var(--accent-ink); }
.caret { flex: none; transition: transform .12s; }
.caret.open { transform: rotate(90deg); }
.t tbody tr.trial-detail:hover td, .trial-detail td { background: var(--panel); }
.trials { display: grid; grid-template-columns: max-content max-content max-content max-content 1fr; column-gap: 24px; padding: 4px 0 6px 24px; font-size: 12px; }
.trials > div { display: contents; }
.trials span { padding: 3px 0; }
.trials .th span { color: var(--text-2); border-bottom: 1px solid var(--line-soft); }
.trials .num { text-align: right; font-variant-numeric: tabular-nums; }
.trials .tr.chosen span { color: var(--text); font-weight: 600; }
.trials .tr.chosen .verdict { color: var(--ok); }
.trials .tr.warn .verdict { color: var(--warn); }
.trials .tr.danger .verdict { color: var(--danger-text); white-space: normal; }
.trials .tr.muted span { color: var(--text-2); }
</style>
