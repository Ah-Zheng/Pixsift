<script setup lang="ts">
defineProps<{ name: string; open: boolean; count?: string }>();
defineEmits<{ toggle: [] }>();
</script>

<template>
  <button type="button" class="ft" :aria-expanded="open" @click="$emit('toggle')">
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" :style="{ transform: `rotate(${open ? 90 : 0}deg)` }"><path d="M9 6l6 6-6 6" /></svg>
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" /></svg>
    <span>{{ name }}/</span>
    <span v-if="count" class="count">{{ count }}</span>
  </button>
</template>

<style scoped>
.ft { display: flex; align-items: center; gap: 6px; margin: -2px -4px; padding: 2px 4px; border: 0; border-radius: 4px; background: transparent; font-weight: 600; cursor: pointer; }
.ft:hover { background: var(--hover); }
.ft svg { flex: none; color: var(--text-2); }
.count { font-weight: 400; color: var(--text-2); }
</style>
