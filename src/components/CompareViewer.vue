<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import SegmentedControl from "./SegmentedControl.vue";
import { api, type OutputFormat } from "../api/tauri";
import { pairId, pairsOf, type CompareItem, type CompareSide } from "../utils/compare";
import { formatSize, qualityLabel, savedPct, trialLabel } from "../utils/format";

const props = defineProps<{ items: CompareItem[]; index: number; format: OutputFormat }>();
const emit = defineEmits<{ close: [] }>();

type Mode = "slider" | "side" | "flicker" | "diff";
type Bg = "dark" | "light" | "checker";

const idx = ref(props.index);
const mode = ref<Mode>("slider");
const bg = ref<Bg>("dark");
const amp = ref("4");
const fit = ref(true);
const scale = ref(1);
const tx = ref(0);
const ty = ref(0);
const split = ref(0.5);
const hold = ref(false);
const panning = ref(false);

const item = computed(() => props.items[idx.value]);
const pairs = computed(() => pairsOf(item.value));
// 一開始比「原圖 ↔ 點的那個格式」；換圖時盡量維持同一種組合
const wanted = ref(`orig-${props.format}`);
const pair = computed(() => pairs.value.find((p) => pairId(p) === wanted.value) ?? pairs.value.find((p) => p[1].key === props.format) ?? pairs.value[0]);
const A = computed(() => pair.value[0]);
const B = computed(() => pair.value[1]);

// ---------- 預覽圖：後端轉成 PNG，前端留 blob URL ----------
interface Loaded { url?: string; w?: number; h?: number; error?: string }
const loaded = reactive(new Map<string, Loaded>());
const CACHE = 8;
function load(path: string) {
  if (loaded.has(path)) {
    const v = loaded.get(path)!; // 重新排到最後，當作最近用過
    loaded.delete(path);
    loaded.set(path, v);
    return;
  }
  loaded.set(path, {});
  api.previewImage(path)
    .then(async (buf) => {
      const url = URL.createObjectURL(new Blob([buf], { type: "image/png" }));
      const img = new Image();
      img.src = url;
      await img.decode();
      if (loaded.has(path)) loaded.set(path, { url, w: img.naturalWidth, h: img.naturalHeight });
      else URL.revokeObjectURL(url);
    })
    .catch((e) => loaded.has(path) && loaded.set(path, { error: String(e) }));
  // 只留最近幾張，大圖很吃記憶體
  const inUse = new Set(pair.value.map((s) => s.path));
  for (const [p, v] of loaded) {
    if (loaded.size <= CACHE) break;
    if (inUse.has(p)) continue;
    if (v.url) URL.revokeObjectURL(v.url);
    loaded.delete(p);
  }
}
watch(pair, (p) => p.forEach((s) => load(s.path)), { immediate: true });
onBeforeUnmount(() => {
  for (const v of loaded.values()) if (v.url) URL.revokeObjectURL(v.url);
  loaded.clear();
});

const la = computed(() => loaded.get(A.value.path) ?? {});
const lb = computed(() => loaded.get(B.value.path) ?? {});
const errors = computed(() =>
  ([[A.value, la.value], [B.value, lb.value]] as const).filter(([, l]) => l.error).map(([s, l]) => `${s.name}：${l.error}`),
);
const ready = computed(() => !!(la.value.url && lb.value.url));
// 兩邊尺寸應該一樣；以 A 為準，B 照 A 的大小畫
const W = computed(() => la.value.w ?? lb.value.w ?? 1);
const H = computed(() => la.value.h ?? lb.value.h ?? 1);

// ---------- 縮放與平移：所有窗格共用 ----------
const stage = ref<HTMLElement | null>(null);
const size = reactive({ w: 0, h: 0 });
let ro: ResizeObserver | null = null;
onMounted(() => {
  ro = new ResizeObserver(() => {
    if (!stage.value) return;
    size.w = stage.value.clientWidth;
    size.h = stage.value.clientHeight;
  });
  if (stage.value) ro.observe(stage.value);
});
onBeforeUnmount(() => ro?.disconnect());

interface View { fit: boolean; scale: number; tx: number; ty: number }
function geom(v: View) {
  const pw = Math.max(1, mode.value === "side" ? (size.w - 2) / 2 : size.w);
  const ph = Math.max(1, size.h);
  const s = v.fit ? Math.min(pw / W.value, ph / H.value) : v.scale;
  const mx = Math.max(0, (W.value * s - pw) / 2);
  const my = Math.max(0, (H.value * s - ph) / 2);
  const x = v.fit ? 0 : Math.min(mx, Math.max(-mx, v.tx));
  const y = v.fit ? 0 : Math.min(my, Math.max(-my, v.ty));
  return { pw, ph, s, tx: x, ty: y, pannable: mx > 0 || my > 0, L: pw / 2 + x - (W.value * s) / 2, T: ph / 2 + y - (H.value * s) / 2 };
}
const g = computed(() => geom({ fit: fit.value, scale: scale.value, tx: tx.value, ty: ty.value }));
const imgStyle = computed(() => ({
  width: `${W.value}px`,
  height: `${H.value}px`,
  transform: `translate(${g.value.L}px, ${g.value.T}px) scale(${g.value.s})`,
  imageRendering: g.value.s > 1.01 ? ("pixelated" as const) : ("auto" as const),
}));
function setPan(x: number, y: number) {
  const n = geom({ fit: false, scale: g.value.s, tx: x, ty: y });
  [tx.value, ty.value] = [n.tx, n.ty];
}
/** 以畫面上的一點為中心縮放（px、py 是看圖區座標，省略時用窗格中心） */
function zoomAt(ns: number, px?: number, py?: number) {
  const cur = g.value;
  let x = px ?? cur.pw / 2;
  const y = py ?? cur.ph / 2;
  if (px !== undefined && mode.value === "side" && x > cur.pw) x -= cur.pw + 2;
  ns = Math.min(64, Math.max(0.05, ns));
  const u = (x - cur.L) / cur.s, v = (y - cur.T) / cur.s;
  const n = geom({ fit: false, scale: ns, tx: x - u * ns - cur.pw / 2 + (W.value * ns) / 2, ty: y - v * ns - cur.ph / 2 + (H.value * ns) / 2 });
  [fit.value, scale.value, tx.value, ty.value] = [false, ns, n.tx, n.ty];
}
function fitView() {
  [fit.value, tx.value, ty.value] = [true, 0, 0];
}

type Zoom = "fit" | "1" | "2" | "4";
const zoomOptions: { value: Zoom; label: string }[] = [
  { value: "fit", label: "符合視窗" }, { value: "1", label: "100%" }, { value: "2", label: "200%" }, { value: "4", label: "400%" },
];
const zoom = computed<Zoom>({
  get: () => (fit.value ? "fit" : (["1", "2", "4"] as const).find((z) => Number(z) === scale.value) ?? ("" as Zoom)),
  set: (z) => (z === "fit" ? fitView() : zoomAt(Number(z))),
});

// ---------- 滑鼠與觸控板 ----------
let drag: { kind: "split" } | { kind: "pan"; x: number; y: number; tx: number; ty: number } | null = null;
function local(e: MouseEvent) {
  const r = stage.value!.getBoundingClientRect();
  return { x: e.clientX - r.left, y: e.clientY - r.top };
}
function onDown(e: PointerEvent) {
  if (e.button !== 0 || !stage.value) return;
  const t = e.target as HTMLElement;
  if (t.closest("[data-nopan]")) return;
  const p = local(e);
  stage.value.setPointerCapture(e.pointerId);
  const div = t.closest<HTMLElement>("[data-divider]");
  if (div) {
    div.focus({ preventScroll: true });
    drag = { kind: "split" };
    split.value = Math.min(1, Math.max(0, p.x / g.value.pw));
    return;
  }
  drag = { kind: "pan", x: p.x, y: p.y, tx: g.value.tx, ty: g.value.ty };
  panning.value = g.value.pannable;
}
function onMove(e: PointerEvent) {
  if (!drag) return;
  const p = local(e);
  if (drag.kind === "split") split.value = Math.min(1, Math.max(0, p.x / g.value.pw));
  else if (!fit.value) setPan(drag.tx + p.x - drag.x, drag.ty + p.y - drag.y);
}
function onUp() {
  drag = null;
  panning.value = false;
}
function onWheel(e: WheelEvent) {
  e.preventDefault();
  // 觸控板捏合會送 ctrlKey；兩指滑動是平移
  if (e.ctrlKey || e.metaKey) {
    const p = local(e);
    zoomAt(g.value.s * Math.exp(-e.deltaY * 0.01), p.x, p.y);
  } else if (!fit.value) setPan(g.value.tx - e.deltaX, g.value.ty - e.deltaY);
}
function onDbl(e: MouseEvent) {
  if ((e.target as HTMLElement).closest("[data-divider],[data-nopan]")) return;
  const p = local(e);
  if (fit.value || scale.value !== 1) zoomAt(1, p.x, p.y);
  else fitView();
}
function onDividerKey(e: KeyboardEvent) {
  const step = e.shiftKey ? 0.1 : 0.02;
  const next: Record<string, number> = { ArrowLeft: split.value - step, ArrowRight: split.value + step, Home: 0, End: 1 };
  if (!(e.key in next)) return;
  e.preventDefault();
  e.stopPropagation();
  split.value = Math.min(1, Math.max(0, next[e.key]));
}

// ---------- 換圖 ----------
function go(d: number) {
  wanted.value = pairId(pair.value);
  idx.value = (idx.value + d + props.items.length) % props.items.length;
  [tx.value, ty.value] = [0, 0];
}
watch(mode, () => (hold.value = false));

// ---------- 鍵盤 ----------
const root = ref<HTMLElement | null>(null);
const closeBtn = ref<HTMLButtonElement | null>(null);
const MODES: Mode[] = ["slider", "side", "flicker", "diff"];
function onKey(e: KeyboardEvent) {
  if (e.key === "Escape") return emit("close");
  if (e.key === "Tab") return trapFocus(e);
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  const m = "1234".indexOf(e.key);
  if (e.key.length === 1 && m >= 0) mode.value = MODES[m];
  else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
    e.preventDefault();
    go(e.key === "ArrowUp" ? -1 : 1);
  } else if (e.key === "f" || e.key === "F") fitView();
  else if (e.key === "=" || e.key === "+") zoomAt(g.value.s * 1.5);
  else if (e.key === "-") zoomAt(g.value.s / 1.5);
  else if (e.key === " " && mode.value === "flicker") {
    e.preventDefault();
    hold.value = true;
  }
}
function onKeyUp(e: KeyboardEvent) {
  if (e.key === " " && hold.value) {
    e.preventDefault();
    hold.value = false;
  }
}
const release = () => (hold.value = false);
function trapFocus(e: KeyboardEvent) {
  const f = [...root.value!.querySelectorAll<HTMLElement>("button:not([disabled]),[tabindex='0']")].filter((x) => x.offsetParent);
  if (!f.length) return;
  if (e.shiftKey && document.activeElement === f[0]) {
    e.preventDefault();
    f[f.length - 1].focus();
  } else if (!e.shiftKey && document.activeElement === f[f.length - 1]) {
    e.preventDefault();
    f[0].focus();
  }
}
onMounted(() => {
  document.addEventListener("keydown", onKey);
  document.addEventListener("keyup", onKeyUp);
  window.addEventListener("blur", release);
  closeBtn.value?.focus();
});
onBeforeUnmount(() => {
  document.removeEventListener("keydown", onKey);
  document.removeEventListener("keyup", onKeyUp);
  window.removeEventListener("blur", release);
});

// ---------- 文字 ----------
const modeOptions = [
  { value: "slider" as Mode, label: "滑桿" }, { value: "side" as Mode, label: "並排" },
  { value: "flicker" as Mode, label: "閃切" }, { value: "diff" as Mode, label: "差異" },
];
const bgOptions = [{ value: "dark" as Bg, label: "深" }, { value: "light" as Bg, label: "淺" }, { value: "checker" as Bg, label: "棋盤格" }];
const ampOptions = [{ value: "1", label: "×1" }, { value: "4", label: "×4" }, { value: "16", label: "×16" }];
const pairOptions = computed(() => pairs.value.map((p) => ({ value: pairId(p), label: `${p[0].name} ↔ ${p[1].name}` })));
const pairModel = computed({ get: () => pairId(pair.value), set: (v: string) => (wanted.value = v) });

/** 輸出相對原圖的增減，例如「−75.2%」「+12.5%」 */
function delta(s: CompareSide) {
  const p = savedPct(item.value.origBytes, s.bytes);
  return { larger: p < 0, text: `${p < 0 ? "+" : "−"}${Math.abs(p).toFixed(1)}%`, abs: `${Math.abs(p).toFixed(1)}%` };
}
function facts(s: CompareSide): { k: string; v: string; tone?: string }[] {
  if (s.key === "orig") return [{ k: "大小", v: formatSize(s.bytes) }, { k: "尺寸", v: `${W.value} × ${H.value}` }];
  const d = delta(s);
  return [
    { k: "大小", v: formatSize(s.bytes) },
    { k: d.larger ? "增加" : "減少", v: d.abs, tone: d.larger ? "warn" : "ok" },
    { k: "畫質", v: qualityLabel(s.psnr) },
    { k: "參數", v: trialLabel(s.trial) },
  ];
}
const tagSub = (s: CompareSide) => (s.key === "orig" ? formatSize(s.bytes) : `${formatSize(s.bytes)}　${delta(s).text}`);
const flick = computed(() => (hold.value ? A.value : B.value));
const keys = computed(() => {
  const k = [{ key: "1–4", label: "切換看法" }, { key: "↑ ↓", label: "上下一張" }, { key: "F", label: "符合視窗" }, { key: "雙擊", label: "100%" }, { key: "⌘ 滾輪", label: "縮放" }];
  if (mode.value === "slider") k.unshift({ key: "← →", label: "移動分隔線" });
  if (mode.value === "flicker") k.unshift({ key: "空白鍵", label: `按住看${A.value.name}` });
  return k;
});
const splitPx = computed(() => split.value * g.value.pw);
// 差異模式：圖片邊緣的半透明抗鋸齒像素相減後不會抵消，放大後變成亮線，所以裁掉圖框最外 1px
const diffStyle = computed(() => {
  const { L, T, s, pw, ph } = g.value;
  const e = (n: number) => `${Math.max(0, n + 1)}px`;
  return {
    isolation: "isolate" as const,
    filter: `brightness(${amp.value})`,
    clipPath: `inset(${e(T)} ${e(pw - L - W.value * s)} ${e(ph - T - H.value * s)} ${e(L)})`,
  };
});
</script>

<template>
  <div ref="root" class="screen cmp" role="dialog" aria-modal="true" aria-labelledby="cmp-path">
    <div class="toolbar">
      <button ref="closeBtn" type="button" class="btn" style="min-height: 30px" title="返回報告（Esc）" @click="emit('close')">返回報告</button>
      <h1 class="title">
        <span id="cmp-path" class="mono">{{ item.path }}</span>
        <span class="count">{{ idx + 1 }} / {{ items.length }}</span>
      </h1>
      <div class="nav">
        <button type="button" class="btn icon" aria-label="上一張（↑）" title="上一張（↑）" :disabled="items.length < 2" @click="go(-1)">
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M2 8l4-4 4 4" fill="none" stroke="currentColor" stroke-width="1.6" /></svg>
        </button>
        <button type="button" class="btn icon" aria-label="下一張（↓）" title="下一張（↓）" :disabled="items.length < 2" @click="go(1)">
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M2 4l4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.6" /></svg>
        </button>
      </div>
    </div>

    <div class="subbar">
      <div v-if="pairOptions.length > 1" class="ctl"><span>比對</span><SegmentedControl v-model="pairModel" :options="pairOptions" label="比對哪兩張" /></div>
      <div class="ctl"><span>看法</span><SegmentedControl v-model="mode" :options="modeOptions" label="看法（快捷鍵 1–4）" /></div>
      <div v-if="mode === 'diff'" class="ctl"><span>放大差異</span><SegmentedControl v-model="amp" :options="ampOptions" label="放大差異" /></div>
      <div class="ctl push">
        <span>縮放</span><SegmentedControl v-model="zoom" :options="zoomOptions" label="縮放" />
        <span class="zoom-read" aria-live="polite">{{ Math.round(g.s * 100) }}%</span>
      </div>
      <div v-if="mode !== 'diff'" class="ctl"><span>背景</span><SegmentedControl v-model="bg" :options="bgOptions" label="背景" /></div>
    </div>

    <main
      ref="stage"
      class="stage"
      :class="{ 'can-pan': g.pannable, panning }"
      :data-bg="mode === 'diff' ? 'black' : bg"
      aria-label="比對區"
      @pointerdown="onDown"
      @pointermove="onMove"
      @pointerup="onUp"
      @pointercancel="onUp"
      @wheel="onWheel"
      @dblclick="onDbl"
    >
      <p v-if="errors.length" role="alert" class="msg">無法顯示：{{ errors.join("；") }}</p>
      <p v-else-if="!ready" class="msg">載入中…</p>

      <template v-else-if="mode === 'side'">
        <div v-for="s in [A, B]" :key="s.key" class="vp">
          <img :src="loaded.get(s.path)!.url" :alt="`${s.name}，${formatSize(s.bytes)}`" draggable="false" :style="imgStyle" />
          <div class="tag"><b>{{ s.name }}</b><span class="sub">{{ tagSub(s) }}</span></div>
        </div>
      </template>

      <template v-else>
        <div class="vp" :style="mode === 'diff' ? diffStyle : undefined">
          <div class="layer"><img :src="la.url" :alt="`${A.name}，${formatSize(A.bytes)}`" draggable="false" :style="imgStyle" /></div>
          <div
            class="layer"
            :style="{
              clipPath: mode === 'slider' ? `inset(0 0 0 ${splitPx}px)` : undefined,
              visibility: mode === 'flicker' && hold ? 'hidden' : undefined,
              mixBlendMode: mode === 'diff' ? 'difference' : undefined,
            }"
          >
            <img :src="lb.url" :alt="`${B.name}，${formatSize(B.bytes)}`" draggable="false" :style="imgStyle" />
          </div>
        </div>

        <!-- 把手本身就是兩邊的標籤：大小與增減寫在視線停留的地方 -->
        <div
          v-if="mode === 'slider'"
          class="divider"
          data-divider
          role="slider"
          tabindex="0"
          :aria-label="`分隔線，左邊${A.name}、右邊${B.name}`"
          aria-valuemin="0"
          aria-valuemax="100"
          :aria-valuenow="Math.round(split * 100)"
          :style="{ left: splitPx + 'px' }"
          @keydown="onDividerKey"
        >
          <div class="grip">
            <div v-for="(s, i) in [A, B]" :key="s.key" class="side" :class="i ? 'b' : 'a'">
              <b>{{ s.name }}</b>
              <small>{{ formatSize(s.bytes) }}</small>
              <small v-if="s.key !== 'orig'" class="delta" :class="{ larger: delta(s).larger }">{{ delta(s).text }}</small>
            </div>
            <div class="knob" aria-hidden="true">
              <svg width="10" height="10" viewBox="0 0 10 10"><path d="M3.5 1.5L0.5 5l3 3.5M6.5 1.5l3 3.5-3 3.5" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
            </div>
          </div>
        </div>

        <template v-if="mode === 'flicker'">
          <div class="tag" :class="{ alt: hold }"><b>{{ flick.name }}</b><span class="sub">{{ formatSize(flick.bytes) }}</span></div>
          <div class="hold" data-nopan>
            <button
              type="button"
              :class="{ on: hold }"
              :aria-pressed="hold"
              @pointerdown.stop="hold = true"
              @pointerup="hold = false"
              @pointercancel="hold = false"
              @pointerleave="hold = false"
            >按住看{{ A.name }}<kbd>空白鍵</kbd></button>
          </div>
        </template>

        <template v-if="mode === 'diff'">
          <div class="tag"><b>{{ A.name }} − {{ B.name }}</b><span class="sub">差異放大 ×{{ amp }}</span></div>
          <div class="legend">黑色＝完全相同，越亮差越多</div>
        </template>
      </template>
    </main>

    <footer class="facts">
      <dl v-for="(s, i) in [A, B]" :key="s.key" :class="i ? 'b' : 'a'" :style="{ order: i * 2 }">
        <div class="side-name">{{ s.name }}</div>
        <div v-for="f in facts(s)" :key="f.k">
          <dt>{{ f.k }}</dt><dd :class="f.tone">{{ f.v }}</dd>
        </div>
      </dl>
      <div class="keys" style="order: 1">
        <span v-for="k in keys" :key="k.key"><kbd>{{ k.key }}</kbd>{{ k.label }}</span>
      </div>
    </footer>
  </div>
</template>

<style scoped>
.cmp { background: var(--panel); }
.cmp .toolbar { gap: 8px 12px; }
.title { flex: 1 1 200px; min-width: 0; display: flex; align-items: baseline; gap: 10px; font-size: 13px; font-weight: 400; }
.title .mono { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12.5px; }
.count { flex: none; font-size: 12px; color: var(--text-2); }
.nav { display: flex; gap: 4px; }
.btn.icon { width: 30px; min-height: 30px; padding: 0; display: inline-grid; place-items: center; }
.subbar { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: 8px 18px; padding: 6px 16px; background: var(--toolbar); border-bottom: 1px solid var(--line); }
.ctl { display: flex; align-items: center; gap: 8px; }
.ctl > span { font-size: 12px; color: var(--text-2); }
.ctl :deep(.seg-btn) { min-height: 26px; padding: 0 12px; white-space: nowrap; }
.zoom-read { min-width: 44px; text-align: right; }
.push { margin-left: auto; }

/* 看圖區：兩種主題都用中性灰，不讓介面的藍色影響判斷 */
.stage { flex: 1 1 0; min-height: 0; position: relative; display: flex; gap: 2px; overflow: hidden; touch-action: none; background: #25282E; }
.stage[data-bg="light"] { background: #E9EBEE; }
.stage[data-bg="checker"] { background: repeating-conic-gradient(#2E3238 0 25%, #23262B 0 50%) 0 0 / 16px 16px; }
.stage[data-bg="black"] { background: #000; }
.stage.can-pan { cursor: grab; }
.stage.panning { cursor: grabbing; }
.msg { position: absolute; inset: 0; display: grid; place-items: center; padding: 24px; text-align: center; color: #B9C3D3; }
.vp { position: relative; flex: 1 1 0; min-width: 0; overflow: hidden; }
.layer { position: absolute; inset: 0; }
.vp img { position: absolute; left: 0; top: 0; max-width: none; transform-origin: 0 0; pointer-events: none; }

.tag { position: absolute; top: 10px; left: 10px; z-index: 2; display: flex; align-items: baseline; gap: 8px; padding: 4px 10px; border-radius: 6px; background: rgba(16,20,28,.78); color: #fff; font-size: 12px; pointer-events: none; }
.tag b { font-weight: 600; }
.tag .sub { color: #B9C3D3; }
.tag.alt { background: var(--accent); }
.tag.alt .sub { color: #DCE3EE; }
.legend { position: absolute; top: 10px; right: 10px; z-index: 2; padding: 4px 10px; border-radius: 6px; background: rgba(16,20,28,.78); color: #D7DEE9; font-size: 12px; pointer-events: none; }

.divider { position: absolute; top: 0; bottom: 0; width: 0; z-index: 3; cursor: ew-resize; outline: none; }
.divider::before { content: ""; position: absolute; top: 0; bottom: 0; left: -1px; width: 2px; background: #fff; box-shadow: 0 0 0 1px rgba(0,0,0,.35); }
.divider::after { content: ""; position: absolute; top: 0; bottom: 0; left: -12px; width: 24px; }
/* 把手：分隔線正好穿過中間的箭頭，兩邊標籤各自往外長 */
.grip { position: absolute; top: 50%; left: 0; width: 0; height: 52px; margin-top: -26px; filter: drop-shadow(0 2px 6px rgba(0,0,0,.35)); }
.side, .knob { position: absolute; top: 0; bottom: 0; background: #fff; color: #17202E; }
.side { display: flex; flex-direction: column; justify-content: center; padding: 0 12px; line-height: 1.25; font-size: 12px; white-space: nowrap; }
.side.a { right: 11px; text-align: right; border-radius: 26px 0 0 26px; padding-left: 16px; }
.side.b { left: 11px; border-radius: 0 26px 26px 0; padding-right: 16px; }
.side b { font-weight: 600; }
.side small { font-size: 11px; color: #55627A; }
.side small.delta { font-weight: 600; color: #14633D; }
.side small.delta.larger { color: #8A4105; }
.knob { left: -11px; width: 22px; display: grid; place-items: center; border-left: 1px solid #D2D9E3; border-right: 1px solid #D2D9E3; color: #55627A; }
.divider:focus-visible::before { left: -2px; width: 4px; background: var(--accent-bar); }
.divider:focus-visible .knob { background: var(--accent-soft); }

.hold { position: absolute; left: 50%; bottom: 16px; z-index: 3; transform: translateX(-50%); }
.hold button { min-height: 34px; padding: 0 16px; border-radius: 999px; border: 0; background: rgba(16,20,28,.82); color: #fff; cursor: pointer; display: flex; align-items: center; gap: 8px; }
.hold button.on { background: var(--accent); }
.hold kbd { background: transparent; color: #fff; border-color: rgba(255,255,255,.5); }

/* 底部左右對應看圖區的 A／B 兩邊 */
.facts { flex: none; display: flex; align-items: center; gap: 6px 16px; min-height: 44px; padding: 6px 16px; background: var(--bar); border-top: 1px solid var(--line-bar); font-size: 12px; color: var(--text-3); }
.facts dl { flex: 1 1 0; min-width: 0; display: flex; flex-wrap: wrap; gap: 2px 16px; }
.facts dl.b { justify-content: flex-end; text-align: right; }
.facts dl > div { display: flex; gap: 6px; align-items: baseline; }
.facts dt { color: var(--text-2); }
.facts dd { font-weight: 600; color: var(--text); }
.facts dd.ok { color: var(--ok); }
.facts dd.warn { color: var(--warn); }
.side-name { font-weight: 700; color: var(--text); }
.keys { flex: 0 1 auto; display: flex; flex-wrap: wrap; justify-content: center; gap: 4px 12px; color: var(--text-2); }
.keys span { display: inline-flex; gap: 4px; align-items: center; }
kbd { display: inline-block; min-width: 18px; padding: 0 4px; border: 1px solid var(--line-ctl); border-bottom-width: 2px; border-radius: 4px; font: 11px/16px ui-monospace, "SF Mono", Menlo, monospace; text-align: center; color: var(--text-3); background: var(--surface); }
@media (max-width: 1000px) { .keys { display: none; } }
</style>
