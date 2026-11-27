import { computed, ref } from "vue";

/** 主題：使用者選過就固定 light／dark，沒選過跟隨系統。與原型相同用 localStorage 記住。 */
export type Theme = "light" | "dark" | "system";
const KEY = "cpwebp-theme";
const media = window.matchMedia("(prefers-color-scheme: dark)");

function stored(): Theme {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : "system";
  } catch {
    return "system";
  }
}

const theme = ref<Theme>(stored());
const systemDark = ref(media.matches);
media.addEventListener("change", (e) => (systemDark.value = e.matches));

function apply() {
  document.documentElement.dataset.theme = theme.value;
}
apply();

export function useTheme() {
  const isDark = computed(() => theme.value === "dark" || (theme.value === "system" && systemDark.value));
  function toggle() {
    theme.value = isDark.value ? "light" : "dark";
    try {
      localStorage.setItem(KEY, theme.value);
    } catch {
      /* 無法寫入時只在本次生效 */
    }
    apply();
  }
  return { theme, isDark, toggle };
}
