<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { useJobStore } from "../stores/job";
import { formatName, formatSize } from "../utils/format";
import { shortPath } from "../utils/path";

const store = useJobStore();
const pf = store.preflight;
const dialog = ref<HTMLDialogElement | null>(null);
const ackDelete = ref(false);

// 用原生 <dialog> 的 showModal：焦點鎖在對話框內、Esc 關閉
watch(
  () => pf.opened,
  async (opened) => {
    ackDelete.value = false;
    await nextTick();
    if (opened && !dialog.value?.open) dialog.value?.showModal();
    else if (!opened && dialog.value?.open) dialog.value.close();
  },
);

const r = computed(() => pf.result);
const formatsLabel = computed(() => r.value?.formats.map(formatName).join(" + ") ?? "");
const destLabel = computed(() => {
  const res = r.value;
  if (!res) return "";
  if (!res.outputRoot) return "各圖片所在的資料夾";
  return shortPath(res.outputRoot) + (store.layout === "perFormatFolder" && store.mode !== "files" ? `（${res.formats.map((f) => f + "/").join("、")}）` : "");
});
const moreOverwrite = computed(() => (r.value ? r.value.overwriteCount - r.value.overwriteSamples.length : 0));
const canStart = computed(() => !!r.value && (r.value.deleteCount === 0 || ackDelete.value));
const startLabel = computed(() => {
  const res = r.value;
  if (!res) return "開始轉檔";
  if (res.deleteCount > 0) return "轉檔並刪除原圖";
  if (res.overwriteCount > 0) return "覆寫並開始";
  return "開始轉檔";
});
</script>

<template>
  <dialog ref="dialog" class="pf" aria-labelledby="pf-title" @cancel.prevent="store.closePreflight()">
    <h2 id="pf-title" class="pf-title">開始前確認</h2>

    <p v-if="pf.checking" class="pf-body muted" role="status">檢查中…</p>

    <div v-else-if="pf.error" class="pf-body">
      <div role="alert" class="banner danger">{{ pf.error }}</div>
    </div>

    <div v-else-if="r" class="pf-body">
      <dl class="summary">
        <div>
          <dt>轉檔</dt>
          <dd><strong>{{ r.convertCount }}</strong> 張（{{ formatSize(r.convertBytes) }}）→ 產生 <strong>{{ r.outputCount }}</strong> 個 {{ formatsLabel }} 檔</dd>
        </div>
        <div v-if="r.skippedCount">
          <dt>跳過</dt>
          <dd><strong>{{ r.skippedCount }}</strong> 張已轉過</dd>
        </div>
        <div v-if="r.copyCount">
          <dt>複製</dt>
          <dd><strong>{{ r.copyCount }}</strong> 個檔案（{{ formatSize(r.copyBytes) }}），保留目錄結構</dd>
        </div>
        <div>
          <dt>輸出到</dt>
          <dd class="mono selectable">{{ destLabel }}</dd>
        </div>
      </dl>

      <div v-if="r.overwriteCount" class="note warn" role="status">
        <strong>{{ r.overwriteCount }} 個檔案已存在，會被覆寫</strong>
        <ul class="mono">
          <li v-for="p in r.overwriteSamples" :key="p">{{ p }}</li>
          <li v-if="moreOverwrite > 0" class="muted">還有 {{ moreOverwrite }} 個</li>
        </ul>
      </div>
      <p v-else-if="r.targetExists" class="note info">目標資料夾已存在，裡面沒有同名檔案，其他檔案不會動到。</p>

      <p v-if="r.clashGroups.length" class="note warn">
        {{ r.clashGroups.length }} 組輸出撞名（{{ r.clashGroups.slice(0, 3).join("、") }}{{ r.clashGroups.length > 3 ? " 等" : "" }}），後者改用保留原副檔名的長檔名。
      </p>

      <div v-if="r.deleteCount" class="note danger" role="alert">
        <strong>轉檔成功後會刪除 {{ r.deleteCount }} 張原始圖，無法復原</strong>
        <span>每種格式都寫出才會刪；比原圖大而保留原圖的不會刪。</span>
        <label class="ack">
          <input v-model="ackDelete" type="checkbox" />
          我了解，轉完後刪除原始圖
        </label>
      </div>
      <p v-else-if="store.mode === 'inPlace'" class="note info">輸出會寫在來源資料夾，原始圖保留。</p>
    </div>

    <div class="pf-actions">
      <button type="button" class="btn" @click="store.closePreflight()">返回修改</button>
      <button
        v-if="!pf.error"
        type="button"
        class="btn primary"
        :class="{ dangerous: r && r.deleteCount > 0 }"
        :disabled="!canStart"
        @click="store.start()"
      >
        {{ startLabel }}
      </button>
    </div>
  </dialog>
</template>

<style scoped>
.pf { width: min(520px, calc(100vw - 48px)); padding: 0; border: 1px solid var(--line); border-radius: 12px; background: var(--surface); color: var(--text); box-shadow: 0 12px 40px rgba(0, 0, 0, 0.25); }
.pf::backdrop { background: rgba(10, 16, 28, 0.45); }
.pf-title { margin: 0; padding: 16px 20px 0; font-size: 15px; font-weight: 600; }
.pf-body { padding: 12px 20px 4px; display: flex; flex-direction: column; gap: 10px; }
.muted { color: var(--text-2); }
.summary { margin: 0; display: flex; flex-direction: column; gap: 6px; }
.summary div { display: grid; grid-template-columns: 56px 1fr; gap: 8px; }
.summary dt { color: var(--text-2); }
.summary dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
.note { margin: 0; padding: 10px 12px; border-radius: 8px; border: 1px solid; font-size: 12.5px; display: flex; flex-direction: column; gap: 4px; }
.note ul { margin: 2px 0 0; padding-left: 18px; font-size: 12px; }
.note.info { background: var(--toolbar); border-color: var(--line); color: var(--text-2); }
.note.warn { background: var(--warn-bg); border-color: var(--warn-line); color: var(--warn-ink); }
.note.danger { background: var(--danger-bg); border-color: var(--danger-line); color: var(--danger-ink); }
.note.danger strong { color: var(--danger-text); }
.ack { display: flex; align-items: center; gap: 8px; min-height: 28px; margin-top: 2px; cursor: pointer; font-weight: 600; }
.ack input { width: 16px; height: 16px; margin: 0; accent-color: var(--danger); }
.pf-actions { display: flex; justify-content: flex-end; gap: 8px; padding: 14px 20px 16px; }
.pf-actions .btn { min-height: 32px; padding: 0 14px; }
/* 深色模式的 --danger 是淺紅，配白字對比不足，危險按鈕兩種模式都用深紅 */
.btn.primary.dangerous:not(:disabled) { background: #A3290F; }
</style>
