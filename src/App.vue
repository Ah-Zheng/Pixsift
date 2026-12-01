<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import AppHeader from "./components/AppHeader.vue";
import SetupView from "./views/SetupView.vue";
import ProgressView from "./views/ProgressView.vue";
import ReportView from "./views/ReportView.vue";
import HelpView from "./views/HelpView.vue";
import { useJobStore } from "./stores/job";

const store = useJobStore();
const dragging = ref(false);
const helpOpen = ref(false);
let unlisten: (() => void) | undefined;

// 拖放只在設定頁（且未開說明頁）生效：一個資料夾或多張圖都當來源，處理模式不變
onMounted(async () => {
  unlisten = await getCurrentWebview().onDragDropEvent((e) => {
    if (store.step !== "setup" || helpOpen.value) return;
    if (e.payload.type === "enter" || e.payload.type === "over") dragging.value = true;
    else if (e.payload.type === "leave") dragging.value = false;
    else if (e.payload.type === "drop") {
      dragging.value = false;
      store.setSources(e.payload.paths);
    }
  });
});
onUnmounted(() => unlisten?.());
</script>

<template>
  <div class="app">
    <AppHeader :step="store.step" :help-open="helpOpen" @toggle-help="helpOpen = !helpOpen" />
    <div class="body">
      <HelpView v-if="helpOpen" @close="helpOpen = false" />
      <div v-show="!helpOpen" class="stage-wrap">
        <SetupView v-if="store.step === 'setup'" />
        <ProgressView v-else-if="store.step === 'progress'" />
        <ReportView v-else />
      </div>
    </div>
    <div v-if="dragging" class="drop" aria-hidden="true"><span>放開以加入資料夾或圖片</span></div>
  </div>
</template>

<style scoped>
.app { height: 100%; display: flex; flex-direction: column; overflow: hidden; }
.body { flex: 1 1 0; min-height: 0; }
.stage-wrap { height: 100%; }
.drop { position: fixed; inset: 48px 0 0; display: flex; align-items: center; justify-content: center; background: color-mix(in srgb, var(--accent-bar) 10%, transparent); border: 2px dashed var(--accent-bar); pointer-events: none; }
.drop span { padding: 10px 16px; border-radius: 8px; background: var(--surface); color: var(--accent-text); font-weight: 600; box-shadow: 0 2px 8px rgba(0,0,0,.12); }
</style>
