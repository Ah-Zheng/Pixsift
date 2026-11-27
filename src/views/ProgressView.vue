<script setup lang="ts">
import { computed, onUnmounted, ref } from "vue";
import { useJobStore } from "../stores/job";
import type { OutputFormat } from "../api/tauri";
import { formatDuration, formatName, formatSize, savedPct, trialLabel } from "../utils/format";
import { baseName, shortPath } from "../utils/path";

const store = useJobStore();
const run = store.run;

// 每秒更新已用時間
const now = ref(Date.now());
const timer = setInterval(() => (now.value = Date.now()), 1000);
onUnmounted(() => clearInterval(timer));

const elapsed = computed(() => (run.done ? run.elapsedMs : now.value - run.startedAt));
const processed = computed(() => run.filesDone);
const copying = computed(() => run.copyTotal > 0 && run.copyDone < run.copyTotal && processed.value === 0 && !run.done);
const pct = computed(() => (run.total ? Math.floor((processed.value / run.total) * 100) : 0));
const failed = computed(() => run.results.filter((r) => r.status === "failed"));
// 選兩種格式時各算各的：同一張原圖的兩份輸出不能把省下的容量相加
const savedOf = (f: OutputFormat) =>
  run.results.reduce((s, r) => (r.format === f && r.written && r.outBytes !== null ? s + (r.origBytes - r.outBytes) : s), 0);
const saved = computed(() => store.formats.map((f) => ({ format: f, bytes: savedOf(f) })));
const eta = computed(() => {
  if (processed.value < 1 || run.done) return null;
  const left = ((elapsed.value / processed.value) * (run.total - processed.value)) / 1000;
  if (left < 60) return "不到 1 分鐘";
  return `約 ${Math.round(left / 60)} 分鐘`;
});
const active = computed(() => Object.values(run.active).sort((a, b) => a.path.localeCompare(b.path)));
const recent = computed(() =>
  run.results
    .filter((r) => r.status !== "failed")
    .slice(-5)
    .reverse(),
);

const sourceText = computed(() => (store.scan?.kind === "folder" ? shortPath(store.scan.root) : `${store.scan?.entries.length ?? 0} 張圖片`));
const targetText = computed(() => {
  if (store.mode === "copy") return baseName(store.target);
  if (store.mode === "inPlace") return "原地";
  return "原圖旁";
});

function stepText(f: { format: OutputFormat | null; index: number; total: number; trial: string | null }) {
  if (!f.trial) return "解碼中";
  // 固定參數只編一次；品質搜尋的次數是上限，找到就可能提早結束
  if (f.format === "avif") return f.total > 1 ? `品質搜尋 ${f.index}/${f.total}：${trialLabel(f.trial)}` : `編碼中：${trialLabel(f.trial)}`;
  return `試轉 ${f.index}/${f.total}：${trialLabel(f.trial)}`;
}
function stepPct(f: { index: number; total: number }) {
  return f.total ? Math.round(((f.index - 0.5) / f.total) * 100) : 4;
}
function deltaText(r: { origBytes: number; outBytes: number | null }) {
  const p = savedPct(r.origBytes, r.outBytes ?? 0);
  return p >= 0 ? `−${p.toFixed(1)}%` : `+${(-p).toFixed(1)}%（體積變大）`;
}
</script>

<template>
  <div class="screen">
    <div class="toolbar">
      <code class="mono chip">{{ sourceText }}</code>
      <span aria-hidden="true" style="color: var(--text-2)">→</span>
      <code class="mono chip">{{ targetText }}</code>
      <span class="pill fmt">{{ store.formatLabel }}</span>
      <button v-if="!run.done" type="button" class="btn" style="margin-left: auto; padding: 0 14px" :disabled="run.cancelling" @click="store.cancel()">
        {{ run.cancelling ? "取消中…" : "取消" }}
      </button>
    </div>

    <section aria-label="整體進度" class="overall">
      <div class="headline">
        <h1 v-if="copying">複製中 {{ run.copyDone }} / {{ run.copyTotal }} 個檔案</h1>
        <h1 v-else>已處理 {{ processed }} / {{ run.total }} 張</h1>
        <span class="pct">{{ pct }}%</span>
      </div>
      <div role="progressbar" aria-label="整體進度" :aria-valuenow="pct" aria-valuemin="0" aria-valuemax="100" class="bar">
        <div :style="{ width: pct + '%' }"></div>
      </div>
      <dl class="stats">
        <div v-for="s in saved" :key="s.format">
          <dt>{{ saved.length > 1 ? `${formatName(s.format)} 已省下` : "已省下" }}</dt><dd>{{ formatSize(s.bytes) }}</dd>
        </div>
        <div v-if="run.skipped"><dt>已轉過跳過</dt><dd>{{ run.skipped }}</dd></div>
        <div><dt>已用時間</dt><dd>{{ formatDuration(elapsed) }}</dd></div>
        <div v-if="eta"><dt>預估剩餘</dt><dd>{{ eta }}</dd></div>
        <div><dt>失敗</dt><dd :style="{ color: failed.length ? 'var(--danger)' : undefined }">{{ failed.length }}</dd></div>
      </dl>
      <div v-if="run.done && run.canceled" role="status" class="banner warn done-banner">
        <span>已取消：處理中的檔案已停止，沒有留下暫存檔。已完成的 {{ processed }} 張保留。</span>
        <button type="button" class="btn link" @click="store.step = 'report'">看已完成部分的報告</button>
      </div>
      <div v-if="run.done && run.error" role="alert" class="banner danger done-banner">
        <!-- 收到 jobStarted 之後才失敗（例如複製途中），目標資料夾可能已有部分檔案 -->
        <span>{{ run.total || run.copyTotal ? "工作中止" : "無法開始" }}：{{ run.error }}</span>
        <button type="button" class="btn link" style="color: var(--danger-text)" @click="store.step = 'setup'">返回設定</button>
      </div>
    </section>

    <main class="main">
      <section aria-label="正在處理" class="active">
        <div class="active-head">
          <h2>正在處理</h2>
          <span>{{ run.concurrency || store.concurrency }} 張同時處理</span>
        </div>
        <ul class="jobs">
          <li v-for="f in active" :key="f.path" class="job">
            <span class="mono path">{{ f.path }}</span>
            <span class="pill fmt" style="font-weight: 400; justify-self: start">{{ f.format ? formatName(f.format) : store.formatLabel }}</span>
            <span style="color: var(--text-3); white-space: nowrap">{{ stepText(f) }}</span>
            <span aria-hidden="true" class="mini"><span :style="{ width: stepPct(f) + '%' }"></span></span>
          </li>
          <li v-if="!active.length" class="idle">{{ run.done ? "已結束" : copying ? "複製檔案中…" : "準備中…" }}</li>
        </ul>
      </section>

      <aside aria-label="失敗與最近完成" class="side">
        <section class="side-group">
          <h2 class="section-title">失敗</h2>
          <p v-if="!failed.length" style="color: var(--text-2); font-size: 12.5px">目前沒有</p>
          <div v-for="r in failed" :key="r.path + ':' + r.format" class="banner danger fail">
            <span class="mono" style="color: var(--danger-ink)">{{ r.path }}<template v-if="store.formats.length > 1">（{{ formatName(r.format) }}）</template></span>
            <span>{{ r.error }}</span>
          </div>
        </section>
        <section class="side-group sep">
          <h2 class="section-title">最近完成</h2>
          <ul class="recent">
            <li v-for="r in recent" :key="r.path + ':' + r.format">
              <span class="mono path">{{ r.path }}<template v-if="store.formats.length > 1"> · {{ formatName(r.format) }}</template></span>
              <span :style="{ color: r.status === 'ok' ? 'var(--ok)' : 'var(--warn)' }">{{ deltaText(r) }}</span>
            </li>
          </ul>
        </section>
      </aside>
    </main>

    <footer class="statusbar">
      <span style="color: var(--text-2)">結果在轉檔結束後列在報告頁</span>
    </footer>
  </div>
</template>

<style scoped>
.overall { flex: none; display: flex; flex-direction: column; gap: 12px; padding: 16px 20px; background: var(--surface); border-bottom: 1px solid var(--line); }
.headline { display: flex; flex-wrap: wrap; align-items: baseline; gap: 8px 16px; }
.headline h1 { font-size: 20px; font-weight: 600; }
.pct { margin-left: auto; font-size: 20px; font-weight: 600; color: var(--accent-text); }
.bar { height: 8px; background: var(--track); border-radius: 999px; overflow: hidden; }
.bar > div { height: 100%; background: var(--accent-bar); border-radius: 999px; transition: width .2s; }
.stats { display: flex; flex-wrap: wrap; gap: 6px 36px; }
.stats > div { display: flex; gap: 8px; align-items: baseline; }
.stats dt { color: var(--text-2); }
.stats dd { font-weight: 600; }
.done-banner { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 12px; }
.main { flex: 1 1 0; min-height: 0; display: flex; flex-wrap: wrap; overflow: auto; }
.active { flex: 999 1 480px; min-width: 0; min-height: 300px; display: flex; flex-direction: column; background: var(--surface); }
.active-head { flex: none; display: flex; justify-content: space-between; gap: 12px; padding: 6px 16px; background: var(--panel); border-bottom: 1px solid var(--line); color: var(--text-2); font-size: 12.5px; }
.active-head h2 { font-size: 12.5px; font-weight: 500; }
.jobs { flex: 1 1 0; min-height: 0; overflow: auto; list-style: none; margin: 0; padding: 0; }
.job { display: grid; grid-template-columns: minmax(0, 1fr) 52px 150px 88px; align-items: center; gap: 12px; padding: 8px 16px; border-bottom: 1px solid var(--line-soft); }
.job:hover { background: var(--hover); }
.path { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mini { height: 4px; background: var(--track); border-radius: 999px; overflow: hidden; }
.mini > span { display: block; height: 100%; background: var(--accent-bar); }
.idle { padding: 16px; color: var(--text-2); }
.side { flex: 1 1 300px; min-width: 0; min-height: 300px; display: flex; flex-direction: column; gap: 16px; padding: 16px; overflow: auto; background: var(--panel); border-left: 1px solid var(--line); }
.side-group { display: flex; flex-direction: column; gap: 8px; }
.sep { padding-top: 14px; border-top: 1px solid var(--line-sect); }
.fail { display: flex; flex-direction: column; gap: 2px; }
.recent { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; font-size: 12.5px; }
.recent li { display: flex; justify-content: space-between; gap: 8px; }
</style>
