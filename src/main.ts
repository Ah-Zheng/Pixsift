import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import "./styles.css";
import "./utils/theme"; // 掛載前先套用主題，避免閃一下淺色

async function boot() {
  // 在一般瀏覽器開 vite dev 時，用假後端預覽畫面
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    (await import("./dev/mockBackend")).installMockBackend();
  }
  createApp(App).use(createPinia()).mount("#app");
}
boot();
