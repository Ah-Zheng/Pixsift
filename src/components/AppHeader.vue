<script setup lang="ts">
import type { Step } from "../stores/job";
import { useTheme } from "../utils/theme";

defineProps<{ step: Step; helpOpen: boolean }>();
const emit = defineEmits<{ toggleHelp: [] }>();
const { isDark, toggle } = useTheme();
const appVersion = __APP_VERSION__;
const steps: { id: Step; label: string }[] = [
  { id: "setup", label: "1 設定" },
  { id: "progress", label: "2 轉檔中" },
  { id: "report", label: "3 報告" },
];
</script>

<template>
  <!-- 整合式標題列：左側留給 macOS 紅綠燈，空白處可拖曳視窗 -->
  <header class="header" data-tauri-drag-region>
    <div class="spacer start" data-tauri-drag-region>
      <span class="brand" data-tauri-drag-region>
        <span class="brand-name" data-tauri-drag-region>Pixsift</span>
        <span class="version" :title="`Pixsift v${appVersion}`" data-tauri-drag-region>v{{ appVersion }}</span>
      </span>
    </div>
    <ol aria-label="步驟" class="steps" data-tauri-drag-region>
      <li v-for="s in steps" :key="s.id" :aria-current="s.id === step ? 'step' : undefined" :class="{ current: s.id === step }" data-tauri-drag-region>
        {{ s.label }}
      </li>
    </ol>
    <div class="spacer end" data-tauri-drag-region>
      <button
        type="button"
        class="help-btn"
        :class="{ active: helpOpen }"
        :aria-pressed="helpOpen"
        :title="helpOpen ? '關閉操作說明（Esc）' : '操作說明'"
        @click="emit('toggleHelp')"
      >
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9.5" /><path d="M9.5 9.5a2.6 2.6 0 0 1 5 .8c0 1.8-2.5 2.2-2.5 3.7" /><circle cx="12" cy="17.2" r=".7" fill="currentColor" stroke="none" /></svg>
        <span>說明</span>
      </button>
      <button type="button" class="theme" :aria-label="isDark ? '切換為淺色模式' : '切換為深色模式'" :title="isDark ? '切換為淺色模式' : '切換為深色模式'" @click="toggle">
        <svg v-if="!isDark" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z" /></svg>
        <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4" /><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" /></svg>
      </button>
    </div>
  </header>
</template>

<style scoped>
.header { flex: none; display: flex; align-items: center; gap: 16px; min-height: 48px; padding: 0 16px; background: linear-gradient(var(--tb-a), var(--tb-b)); border-bottom: 1px solid var(--tb-line); }
.spacer { flex: 1 1 0; min-height: 48px; display: flex; align-items: center; }
.spacer.start { padding-left: 68px; }
.spacer.end { justify-content: flex-end; gap: 4px; }
.brand { display: inline-flex; align-items: center; gap: 6px; user-select: none; }
.brand-name { font-size: 12.5px; font-weight: 600; color: var(--text-3); letter-spacing: .01em; }
.version { padding: 1px 6px; border-radius: 999px; background: var(--track); color: var(--text-2); font: 500 11px/16px ui-monospace, "SF Mono", Menlo, monospace; font-variant-numeric: tabular-nums; }
.steps { list-style: none; margin: 0; padding: 2px; display: flex; gap: 2px; background: var(--track-step); border-radius: 8px; font-size: 12px; }
.steps li { padding: 4px 18px; color: var(--text-3); border-radius: 6px; }
.steps li.current { background: var(--seg-on); color: var(--text); font-weight: 600; box-shadow: 0 1px 2px rgba(0,0,0,.15); }
.help-btn { display: inline-flex; align-items: center; gap: 5px; height: 28px; padding: 0 8px; border: 0; border-radius: 6px; background: transparent; color: var(--text-2); font-size: 12px; cursor: pointer; }
.help-btn:hover { background: var(--track); color: var(--text); }
.help-btn.active { background: var(--accent-soft); color: var(--accent-ink); font-weight: 600; }
.theme { display: flex; align-items: center; justify-content: center; width: 28px; height: 28px; border: 0; border-radius: 6px; background: transparent; color: var(--text-2); cursor: pointer; }
.theme:hover { background: var(--track); }
</style>
