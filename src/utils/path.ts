import { homeDir } from "@tauri-apps/api/path";
import { ref } from "vue";

const home = ref<string | null>(null);
homeDir().then((h) => (home.value = h.replace(/\/$/, ""))).catch(() => {});

/** 把家目錄縮寫成 ~，與原型顯示一致。 */
export function shortPath(p: string | null | undefined): string {
  if (!p) return "";
  const h = home.value;
  return h && (p === h || p.startsWith(h + "/")) ? "~" + p.slice(h.length) : p;
}

export function baseName(p: string): string {
  return p.replace(/\/$/, "").split("/").pop() ?? p;
}
