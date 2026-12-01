<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";

const emit = defineEmits<{ close: [] }>();
const appVersion = __APP_VERSION__;

interface Section {
  id: string;
  label: string;
}

const sections: Section[] = [
  { id: "quickstart", label: "快速上手" },
  { id: "modes", label: "模式與輸出結構" },
  { id: "compression", label: "壓縮策略與進階設定" },
  { id: "report", label: "報告與新舊圖比對" },
  { id: "faq", label: "常見問題" },
];

const activeId = ref<string>(sections[0].id);
const scroller = ref<HTMLElement | null>(null);
const closeBtn = ref<HTMLButtonElement | null>(null);

function jumpTo(id: string) {
  const container = scroller.value;
  const target = container?.querySelector<HTMLElement>(`#help-${id}`);
  if (!container || !target) return;
  activeId.value = id;
  container.scrollTo({ top: target.offsetTop - 20, behavior: "smooth" });
}

function onScroll() {
  const container = scroller.value;
  if (!container) return;
  const top = container.scrollTop + 48;
  let current = sections[0].id;
  for (const s of sections) {
    const el = container.querySelector<HTMLElement>(`#help-${s.id}`);
    if (el && el.offsetTop <= top) current = s.id;
  }
  activeId.value = current;
}

function onKey(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopImmediatePropagation();
    emit("close");
  }
}

onMounted(() => {
  document.addEventListener("keydown", onKey, true);
  closeBtn.value?.focus();
});
onBeforeUnmount(() => {
  document.removeEventListener("keydown", onKey, true);
});

const shortcuts = [
  { keys: ["1", "2", "3", "4"], desc: "切換比對看法（滑桿 / 並排 / 閃切 / 差異）" },
  { keys: ["←", "→"], desc: "滑桿模式微調分隔線（搭配 Shift 每次移動 10%）" },
  { keys: ["空白鍵"], desc: "閃切模式按住看左方原圖，放開回右方輸出" },
  { keys: ["↑", "↓"], desc: "切換上一張 / 下一張圖片" },
  { keys: ["F"], desc: "縮放至符合視窗大小" },
  { keys: ["+", "-"], desc: "放大 / 縮小檢視倍率" },
  { keys: ["雙擊"], desc: "在 100% 原始尺寸與符合視窗之間切換" },
  { keys: ["⌘ + 滾輪"], desc: "以游標位置為中心縮放（觸控板支援雙指捏合與平移）" },
  { keys: ["Esc"], desc: "關閉比對畫面或操作說明" },
];
</script>

<template>
  <div class="screen help" role="region" aria-label="操作說明">
    <div class="toolbar">
      <button ref="closeBtn" type="button" class="btn" style="min-height: 30px" title="返回目前畫面（Esc）" @click="emit('close')">
        返回
      </button>
      <h1 class="help-title">Pixsift 操作說明</h1>
      <span class="help-ver">v{{ appVersion }}</span>
      <span class="help-sub">PNG / JPG 批次轉 WebP、AVIF 壓縮工具指南</span>
      <span class="help-esc"><kbd>Esc</kbd> 返回</span>
    </div>

    <div class="layout">
      <nav aria-label="說明目錄" class="toc">
        <p class="toc-head">目錄</p>
        <ul>
          <li v-for="s in sections" :key="s.id">
            <button
              type="button"
              class="toc-link"
              :class="{ active: activeId === s.id }"
              :aria-current="activeId === s.id ? 'location' : undefined"
              @click="jumpTo(s.id)"
            >
              {{ s.label }}
            </button>
          </li>
        </ul>
      </nav>

      <main ref="scroller" class="content selectable" @scroll.passive="onScroll">
        <div class="prose">
          <!-- 1. 快速上手 -->
          <section id="help-quickstart" class="sect">
            <h2>快速上手</h2>
            <p class="lead">
              Pixsift 會針對每張 PNG 與 JPG 自動試轉多組參數，在維持畫質的前提下挑出體積最小的 WebP 或 AVIF。
              整個流程分為三個步驟，開啟本說明不會中斷目前的設定、轉檔進度或報告。
            </p>
            <ol class="steps-grid">
              <li class="card">
                <span class="step-no">1</span>
                <div>
                  <h3>選擇來源</h3>
                  <p>點「選擇資料夾…」掃描整個目錄，或點「選擇圖片…」挑選多張 PNG / JPG；也可以直接將資料夾或圖片拖進視窗。</p>
                </div>
              </li>
              <li class="card">
                <span class="step-no">2</span>
                <div>
                  <h3>調整設定並確認</h3>
                  <p>在右側選擇處理模式、輸出格式（WebP / AVIF）與輸出結構。按下「開始轉檔」後，會先跳出<strong>開始前確認</strong>摘要覆寫與刪除清單。</p>
                </div>
              </li>
              <li class="card">
                <span class="step-no">3</span>
                <div>
                  <h3>查看報告與比對</h3>
                  <p>轉檔完成後會自動進入報告頁，可檢視省下的容量、展開每組試轉明細、匯出 CSV，或在同畫面比對新舊圖畫質。</p>
                </div>
              </li>
            </ol>
            <div class="banner info">
              <strong>安全設計：</strong>預設採用「複製到目標」模式，不會改動原始資料夾。轉檔途中隨時可點右上角「取消」，已完成檔案會保留，處理中的檔案會乾淨停止、不留暫存殘檔。
            </div>
          </section>

          <!-- 2. 模式與輸出結構 -->
          <section id="help-modes" class="sect">
            <h2>模式與輸出結構</h2>

            <h3>處理模式</h3>
            <div class="two-col">
              <div class="card">
                <h4>複製到目標（預設，較安全）</h4>
                <p>將轉出的圖寫入指定的目標資料夾，原始圖片完全不動。若來源是資料夾，其他不轉檔的圖檔（如 SVG、GIF、ICO、WebP、BMP、TIFF、HEIC、AVIF）也會依原本目錄結構一併複製。</p>
              </div>
              <div class="card">
                <h4>原地處理</h4>
                <p>直接在來源資料夾（或各圖片所在資料夾）產生新格式檔案，其他圖檔與非圖檔皆不處理。可額外勾選「轉檔成功後刪除原始圖」，開始前需二次確認才生效。</p>
              </div>
            </div>
            <div class="banner warn">
              <strong>刪除原圖保護機制：</strong>即使勾選刪除原始圖，也只有在「所有選取的格式都成功寫出」時才會刪除原圖；若某張圖轉檔失敗，或因體積變大／未達畫質下限而保留原圖，該張原圖絕不會被刪除。
            </div>

            <h3>輸出結構</h3>
            <table class="info-table">
              <thead>
                <tr>
                  <th scope="col">選項</th>
                  <th scope="col">輸出範例</th>
                  <th scope="col">適用情境</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td><strong>與原圖同層</strong></td>
                  <td><code class="mono">目標/img/a.webp</code></td>
                  <td>直接取代或與原圖並存，維持原本相對路徑。原地處理多張散圖時固定為此模式。</td>
                </tr>
                <tr>
                  <td><strong>依格式分資料夾</strong></td>
                  <td><code class="mono">目標/webp/img/a.webp</code><br /><code class="mono">目標/avif/img/a.avif</code></td>
                  <td>同時輸出 WebP 與 AVIF，或想把轉出結果集中分開管理時使用。</td>
                </tr>
              </tbody>
            </table>

            <h3>同名檔案（撞名）與跳過已轉過</h3>
            <ul class="bullets">
              <li><strong>輸出撞名自動改名：</strong>若同目錄下同時存在 <code class="mono">icon.png</code> 與 <code class="mono">icon.jpg</code>，轉成 WebP 會撞名。系統會自動讓後者保留原副檔名（例如 <code class="mono">icon.png.webp</code>），並在檔案清單與開始前確認中以橘色提示。</li>
              <li><strong>跳過已轉過的圖（進階設定，預設開啟）：</strong>若輸出位置或原圖旁已存在同名的 WebP／AVIF，該格式會自動跳過不重轉也不覆寫；若想以新參數重跑，將此選項關閉即可。</li>
            </ul>
          </section>

          <!-- 3. 壓縮策略與進階設定 -->
          <section id="help-compression" class="sect">
            <h2>壓縮策略與進階設定</h2>
            <p class="lead">
              Pixsift 以 <strong>PSNR（峰值訊噪比，單位 dB）</strong> 衡量壓縮後與原圖的差異，<strong>40 dB 以上</strong>代表視覺上幾乎難以分辨差異，「無損」則代表像素 100% 一致。
            </p>

            <h3>自動挑選規則</h3>
            <ol class="bullets num">
              <li>同一張圖的所有試轉組別都會測完，優先從<strong>比原圖小</strong>的結果中，挑選<strong>畫質分級（Tier）最高</strong>、同級裡<strong>體積最小</strong>的那一組。</li>
              <li>若所有試轉結果都比原圖大，則先取體積最小的一組作為保底，再依「比原圖大時」設定決定是否寫出。</li>
            </ol>

            <h3>進階參數說明</h3>
            <dl class="param-list">
              <div class="param-item">
                <dt>WebP 試轉順序</dt>
                <dd>
                  <strong>PNG</strong> 會依序測試「無損 → 有損 q50–100 二分搜尋 → 近無損 0–80 二分搜尋」；
                  <strong>JPG</strong> 先做「有損 q50–100 二分搜尋」，若比原圖大或開啟 40 dB 下限卻未達標，再補試「近無損 0–80 二分搜尋」。
                </dd>
              </div>
              <div class="param-item">
                <dt>WebP 無損壓縮</dt>
                <dd>
                  套用於 PNG 第一組試轉與無損保底。<strong>平衡（-z 6）</strong>速度快約 20 倍、體積通常只多 1%～2%；<strong>最小體積（-z 9）</strong>較慢，但對大色塊或漸層截圖可進一步壓小。
                </dd>
              </div>
              <div class="param-item">
                <dt>AVIF 策略</dt>
                <dd>
                  <strong>固定參數</strong>（PNG <code class="mono">q80 s3 4:4:4</code>、JPG <code class="mono">q75 s4</code>）速度較穩；
                  <strong>品質搜尋</strong>會在設定的品質範圍（預設 <code class="mono">50–95</code>）內二分搜尋 PSNR ≥ 40 dB 的最小檔，最多編碼 6 次，體積更省但耗時約為固定參數的 4 倍。
                </dd>
              </div>
              <div class="param-item">
                <dt>畫質未達 40 dB 時</dt>
                <dd>
                  <ul>
                    <li><strong>照樣輸出（預設）：</strong>不強制 40 dB 下限，直接採用畫質最高的一組結果。</li>
                    <li><strong>改用無損：</strong>啟用 40 dB 下限，沒達標時改以數學無損輸出（畫質一定達標，但體積可能變大）。</li>
                    <li><strong>保留原圖，不輸出：</strong>啟用 40 dB 下限，沒達標就不寫出新檔，狀態標記為「未達 40 dB」。</li>
                  </ul>
                </dd>
              </div>
              <div class="param-item">
                <dt>比原圖大時</dt>
                <dd>
                  可選<strong>仍輸出新格式</strong>（確保目標一律有新格式檔，狀態標記為「體積變大」），或<strong>保留原圖</strong>（不寫出較大的檔案）。
                </dd>
              </div>
              <div class="param-item">
                <dt>同時處理張數</dt>
                <dd>
                  控制平行轉檔的執行緒數量（預設 4，可設 1–64）。電腦核心數多可調高加速；若開啟 AVIF 品質搜尋且同時要操作其他軟體，建議維持較低數值以減少風扇與記憶體負載。
                </dd>
              </div>
            </dl>
          </section>

          <!-- 4. 報告與新舊圖比對 -->
          <section id="help-report" class="sect">
            <h2>報告與新舊圖比對</h2>

            <h3>報告頁功能</h3>
            <ul class="bullets">
              <li><strong>總計長條圖：</strong>同時轉 WebP 與 AVIF 時會分格式獨立統計，不會重複加總原圖大小；同一張圖若兩種格式都有輸出，較小的那份旁會標示「較小」。</li>
              <li><strong>篩選、排序與檢視切換：</strong>可依狀態篩選、點任一欄標題做升／降冪排序，或在「平面」與「依資料夾」兩種檢視間切換。</li>
              <li><strong>展開試轉明細：</strong>點擊「採用參數」欄的箭頭（例如「試 8 組」），可展開查看每一組參數的體積、佔原圖比例、PSNR 畫質與採用／淘汰原因。</li>
              <li><strong>快速操作：</strong>點擊檔名可直接在 Finder 顯示該輸出檔；工具列提供「在 Finder 顯示」、「匯出 CSV」與「再轉一批」。</li>
            </ul>

            <h3>狀態標籤一覽</h3>
            <div class="pills-grid">
              <div class="pill-row"><span class="pill ok">成功</span><span>已寫出且體積比原圖小，畫質符合規則。</span></div>
              <div class="pill-row"><span class="pill larger">體積變大</span><span>所有試轉結果都不比原圖小（依設定寫出最小組或保留原圖）。</span></div>
              <div class="pill-row"><span class="pill belowFloor">未達 40 dB</span><span>已啟用 40 dB 下限且選擇保留原圖，因沒有達標組別而未寫出。</span></div>
              <div class="pill-row"><span class="pill failed">失敗</span><span>原圖損毀、無法解碼或寫入失敗，右側會顯示錯誤原因。</span></div>
            </div>

            <h3>新舊圖比對視窗</h3>
            <p>點擊任一列的「比對」按鈕，或<strong>直接雙擊該列</strong>，即可在同畫面檢視原圖與輸出圖（若同時轉出 WebP 與 AVIF，也可在上方切換比對 WebP ↔ AVIF）。</p>
            <div class="four-col">
              <div class="card">
                <h4>1 滑桿</h4>
                <p>左右拖曳中央把手對照原圖與輸出，把手本身即時標示兩側大小與增減幅度。</p>
              </div>
              <div class="card">
                <h4>2 並排</h4>
                <p>左右分割同步縮放與平移，適合整體構圖與大範圍細節比對。</p>
              </div>
              <div class="card">
                <h4>3 閃切</h4>
                <p>按住空白鍵或下方按鈕瞬切原圖，放開回輸出圖，最容易抓出細微色偏或模糊。</p>
              </div>
              <div class="card">
                <h4>4 差異</h4>
                <p>逐像素相減（純黑＝完全相同，越亮差越多），可切換 ×1 / ×4 / ×16 放大微弱差異。</p>
              </div>
            </div>

            <h3>比對視窗快捷鍵</h3>
            <table class="info-table keys-table">
              <thead>
                <tr>
                  <th scope="col">按鍵</th>
                  <th scope="col">功能</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="s in shortcuts" :key="s.desc">
                  <td class="key-cell">
                    <kbd v-for="k in s.keys" :key="k">{{ k }}</kbd>
                  </td>
                  <td>{{ s.desc }}</td>
                </tr>
              </tbody>
            </table>
          </section>

          <!-- 5. 常見問題 -->
          <section id="help-faq" class="sect">
            <h2>常見問題</h2>
            <div class="faq-list">
              <details class="faq" open>
                <summary>支援哪些圖片格式？資料夾裡有其他檔案怎麼辦？</summary>
                <p>目前會轉換 <strong>PNG</strong>、<strong>JPG / JPEG</strong>。若選擇整個資料夾且使用「複製到目標」模式，其他常見圖檔（GIF、SVG、ICO、WebP、BMP、TIFF、HEIC、AVIF）會原封不動複製到目標資料夾保留目錄結構；非圖檔與隱藏檔則不會掃描。若是「原地處理」模式，其他檔案皆略過不動。</p>
              </details>
              <details class="faq">
                <summary>為什麼有些圖片轉成 WebP / AVIF 後反而比原圖大？</summary>
                <p>常見於原本已經極度壓縮的小 JPG，或是開啟「畫質未達 40 dB 時改用無損」導致退回無損編碼。可在進階設定將「比原圖大時」改為<strong>保留原圖</strong>，避免寫出較大的檔案。</p>
              </details>
              <details class="faq">
                <summary>轉檔進行到一半按「取消」會不會留下壞掉的檔案？</summary>
                <p>不會。寫檔採用安全流程，取消後正在處理的圖片會中止且不留暫存檔，先前已完成的圖片與對應報告都會完整保留。</p>
              </details>
              <details class="faq">
                <summary>為什麼點某列的「比對」按鈕是反灰的？</summary>
                <p>只有在「原圖仍在磁碟上」且「至少有一種新格式已實際寫出」時才能比對。例如已勾選刪除原圖、或該圖轉檔失敗／未寫出時，游標移到按鈕旁會顯示無法比對的原因。</p>
              </details>
              <details class="faq">
                <summary>介面可以切換深色模式嗎？</summary>
                <p>可以，點視窗標題列最右側的月亮／太陽圖示即可在淺色與深色主題之間切換；比對看圖區也另外提供「深 / 淺 / 棋盤格」三種背景，方便檢視含透明通道的 PNG。</p>
              </details>
            </div>
          </section>
        </div>
      </main>
    </div>
  </div>
</template>

<style scoped>
.help { background: var(--surface); }
.help-title { font-size: 14px; font-weight: 600; }
.help-ver { padding: 1px 6px; border-radius: 999px; background: var(--track); color: var(--text-2); font: 500 11px/16px ui-monospace, "SF Mono", Menlo, monospace; font-variant-numeric: tabular-nums; }
.help-sub { font-size: 12px; color: var(--text-2); }
.help-esc { margin-left: auto; display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--text-2); }

.layout { flex: 1 1 0; min-height: 0; display: flex; overflow: hidden; }
.toc { flex: none; width: 200px; padding: 16px 12px; background: var(--panel); border-right: 1px solid var(--line); overflow: auto; }
.toc-head { font-size: 11.5px; font-weight: 600; color: var(--text-2); padding: 0 10px 8px; letter-spacing: .04em; }
.toc ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
.toc-link { width: 100%; text-align: left; border: 0; border-radius: 6px; padding: 7px 10px; background: transparent; color: var(--text-3); cursor: pointer; font-size: 12.5px; }
.toc-link:hover { background: var(--hover); color: var(--text); }
.toc-link.active { background: var(--accent-soft); color: var(--accent-ink); font-weight: 600; }

.content { flex: 1 1 0; min-width: 0; overflow: auto; padding: 24px 32px 48px; }
.prose { max-width: 780px; display: flex; flex-direction: column; gap: 36px; }
.sect { display: flex; flex-direction: column; gap: 12px; scroll-margin-top: 20px; }
.sect + .sect { padding-top: 28px; border-top: 1px solid var(--line-soft); }
.sect h2 { font-size: 17px; font-weight: 700; color: var(--text); }
.sect h3 { font-size: 13.5px; font-weight: 600; color: var(--text); margin-top: 6px; }
.sect h4 { font-size: 13px; font-weight: 600; color: var(--text); margin: 0 0 4px; }
.sect p { color: var(--text-3); line-height: 1.6; }
.lead { font-size: 13.5px; color: var(--text-3); }

.steps-grid { list-style: none; margin: 4px 0 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 12px; }
.steps-grid li { display: flex; gap: 12px; align-items: flex-start; }
.step-no { flex: none; width: 24px; height: 24px; border-radius: 999px; background: var(--accent); color: var(--on-accent); font-size: 12px; font-weight: 700; display: grid; place-items: center; margin-top: 1px; }
.steps-grid h3 { margin: 0 0 4px; font-size: 13px; }
.steps-grid p { font-size: 12.5px; }

.two-col { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 12px; }
.four-col { display: grid; grid-template-columns: repeat(auto-fit, minmax(165px, 1fr)); gap: 10px; }
.card { padding: 12px 14px; border-radius: 8px; background: var(--panel); border: 1px solid var(--line-soft); }
.card p { font-size: 12.5px; line-height: 1.55; }

.banner.info { background: var(--accent-soft); border: 1px solid var(--line); color: var(--accent-ink); line-height: 1.55; }

.bullets { margin: 0; padding-left: 20px; display: flex; flex-direction: column; gap: 6px; color: var(--text-3); line-height: 1.6; }
.bullets.num { list-style: decimal; }
.bullets strong { color: var(--text); }

.info-table { width: 100%; border-collapse: collapse; font-size: 12.5px; border: 1px solid var(--line); border-radius: 8px; overflow: hidden; }
.info-table th { text-align: left; font-weight: 600; color: var(--text-2); background: var(--panel); padding: 8px 12px; border-bottom: 1px solid var(--line); }
.info-table td { padding: 8px 12px; border-bottom: 1px solid var(--line-soft); color: var(--text-3); vertical-align: top; line-height: 1.55; }
.info-table tbody tr:last-child td { border-bottom: 0; }
.info-table code.mono { padding: 1px 5px; border-radius: 4px; background: var(--code); color: var(--text); }
.prose code.mono { padding: 1px 5px; border-radius: 4px; background: var(--code); color: var(--text); }

.param-list { display: flex; flex-direction: column; gap: 10px; }
.param-item { display: grid; grid-template-columns: 148px 1fr; gap: 8px 16px; padding: 10px 14px; border-radius: 8px; background: var(--panel); border: 1px solid var(--line-soft); }
.param-item dt { font-weight: 600; color: var(--text); }
.param-item dd { color: var(--text-3); line-height: 1.55; }
.param-item dd ul { margin: 0; padding-left: 18px; display: flex; flex-direction: column; gap: 4px; }

.pills-grid { display: flex; flex-direction: column; gap: 8px; padding: 12px 14px; border-radius: 8px; background: var(--panel); border: 1px solid var(--line-soft); }
.pill-row { display: grid; grid-template-columns: 88px 1fr; align-items: center; gap: 12px; font-size: 12.5px; color: var(--text-3); }
.pill-row .pill { justify-self: start; }

.keys-table .key-cell { white-space: nowrap; display: flex; flex-wrap: wrap; gap: 4px; }
kbd { display: inline-block; min-width: 20px; padding: 0 5px; border: 1px solid var(--line-ctl); border-bottom-width: 2px; border-radius: 4px; font: 11px/18px ui-monospace, "SF Mono", Menlo, monospace; text-align: center; color: var(--text-3); background: var(--surface); }

.faq-list { display: flex; flex-direction: column; gap: 8px; }
.faq { border: 1px solid var(--line-soft); border-radius: 8px; background: var(--panel); padding: 10px 14px; }
.faq summary { cursor: pointer; font-weight: 600; color: var(--text); list-style: none; display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.faq summary::-webkit-details-marker { display: none; }
.faq summary::after { content: "+"; font-size: 15px; color: var(--text-2); font-weight: 400; }
.faq[open] summary::after { content: "−"; }
.faq p { margin-top: 8px; font-size: 12.5px; line-height: 1.6; color: var(--text-3); }

@media (max-width: 720px) {
  .layout { flex-direction: column; }
  .toc { width: auto; border-right: 0; border-bottom: 1px solid var(--line); padding: 8px 12px; }
  .toc-head { display: none; }
  .toc ul { flex-direction: row; flex-wrap: nowrap; overflow-x: auto; gap: 4px; }
  .toc-link { width: auto; white-space: nowrap; padding: 5px 10px; }
  .content { padding: 16px 16px 32px; }
  .param-item { grid-template-columns: 1fr; }
}
</style>
