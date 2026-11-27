<script setup lang="ts" generic="T extends string">
defineProps<{ options: { value: T; label: string; disabled?: boolean }[]; modelValue: T; label: string; stretch?: boolean }>();
defineEmits<{ "update:modelValue": [value: T] }>();
</script>

<template>
  <div role="group" :aria-label="label" class="seg" :class="{ stretch }">
    <button
      v-for="o in options"
      :key="o.value"
      type="button"
      class="seg-btn"
      :class="{ on: o.value === modelValue }"
      :aria-pressed="o.value === modelValue"
      :disabled="o.disabled"
      @click="$emit('update:modelValue', o.value)"
    >
      {{ o.label }}
    </button>
  </div>
</template>

<style scoped>
.seg { display: flex; flex-wrap: wrap; gap: 2px; padding: 2px; background: var(--track); border-radius: 8px; }
.seg-btn { min-height: 28px; padding: 0 14px; border: 0; border-radius: 6px; background: transparent; color: var(--text-3); cursor: pointer; }
.seg-btn:hover:not(:disabled):not(.on) { background: var(--hover); }
.seg-btn.on { background: var(--seg-on); color: var(--text); font-weight: 600; box-shadow: 0 1px 2px rgba(0,0,0,.15); }
.seg-btn:disabled { cursor: default; color: var(--text-2); }
.stretch .seg-btn { flex: 1 1 0; min-height: 30px; padding: 0 8px; }
</style>
