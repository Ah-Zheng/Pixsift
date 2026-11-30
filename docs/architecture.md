# cpwebp 桌面應用 架構規劃

> [!NOTE] 核心定位
> 把 `~/Desktop/cmd/cpwebp.sh` 的功能做成桌面應用：選資料夾、按開始、即時看進度、最後看可排序的壓縮報告。轉檔邏輯移到 Rust 後端（Tauri 2），畫面用 Vue 3 + TypeScript。第一版目標是「行為與腳本一致」，再修掉腳本已知的問題。

---

## 目前進度（交接用，2026-11-27 15:41）

> [!TIP] 換裝置接續時先讀這段
> 跟 AI 說「接續 cpwebp 桌面應用」，AI 會先讀這份文件再往下談。本文件原本放在 Obsidian Vault，2026-11-27 起改在專案內維護（`docs/architecture.md`）。

- **階段**：M0、M1、M1.5（AVIF 固定參數與品質搜尋）、M2、M3、M4 完成，M5 已產出 Universal .dmg（尚待在另一台 Mac 驗收，見「M5 打包結果」），WebP 與 AVIF 都能實際轉檔。M4 補上「開始前確認」預檢對話框（覆寫、撞名、原地刪原圖要再勾確認）。AVIF 品質搜尋已接上進階設定（預設仍是固定參數），實測見「AVIF 品質搜尋實測」。
- **程式碼**：本專案（git，初次 commit `29cc01c`，分支 master；套件管理改用 pnpm，`cb231c1`）。開發指令、模組對照見 `README.md`。
- **驗證狀態**：Rust 測試 86 項全過（2026-11-30 近無損退路後）、clippy 0 警告、前端型別檢查與建置通過；WebP＋AVIF 的三個畫面、預檢對話框、AVIF 品質搜尋設定與進度文字用瀏覽器假後端（`src/dev/mockBackend.ts`）點過一輪，主控台無錯誤。**真 App 視窗內的點擊流程尚未實測**（終端機沒有螢幕錄製權限，無法截圖），拖放、資料夾對話框、預檢對話框（原生 `<dialog>`，WKWebView 上未試）、在 Finder 顯示、匯出 CSV 需要人工試一次。
- **2026-11-27 除錯一輪**（讀碼找問題，每項先寫紅燈測試再修）：
    1. 透明 PNG 的 PSNR：兩邊都完全透明的像素只比 alpha、不比 RGB（原本 WebP 無損會被算成「有損 16 dB」、Tier 0，挑選改選到體積最小的低畫質結果）。**與腳本的分數不再一致**，見下方 M1「新發現」。
    2. 圖片來源（當時的單一檔案模式）：不同資料夾的同名圖（`a/logo.png`、`b/logo.png`）路徑改為相對於共同上層資料夾，進度與報告不再混成同一筆；輸出仍在各自原圖旁。
    3. JPG 套用 EXIF 方向再編碼（輸出不帶 EXIF，原本手機直拍的照片會躺著）。腳本沒有這一步。
    4. 預檢：輸出會蓋掉同一批複製過去的檔案（依格式分資料夾、來源本身已有 `webp/` 時）也列入「會被覆寫」。
    5. 前端：「再轉一批」不再把自選的目標資料夾重設成預設（之後改成清除來源，見下方紀錄）；掃描中再拖入來源時只採用最後一次結果；「開始」連點不會開兩個工作；取消失敗可再按、拿到工作 id 前按取消會補送；中途失敗的提示改為「工作中止」。
- **下一步**：
    1. 用 `pnpm dev` 或打包好的 App 實際跑一批圖（含勾 AVIF、AVIF 品質搜尋、原地＋刪原圖、目標已有舊輸出），回報畫面或行為問題。
    2. M5 驗收：把 `cpwebp_0.1.0_universal.dmg` 拿到另一台沒裝 webp、libavif 的 Mac（最好是 Apple Silicon）安裝並轉一批圖。
    3. 決定要不要申請 Apple Developer ID 做正式簽章與公證（目前只有 ad-hoc，別台第一次開要右鍵「打開」）。
    4. 細搜尋的三項後續（AVIF 級距、WebP 下限、PNG 無損優先），見「待確認」最後三項；建議先做 AVIF 依量化級去重。
- **之前的階段**：規劃與 UI 原型（2026-11-26）。
- **已定案**：
    - 技術：Tauri 2 + Vue 3 + TS + Pinia；轉檔邏輯全在 Rust，直接呼叫 libwebp／libavif，不用 cwebp sidecar。
    - 輸出格式：WebP 預設勾，AVIF 預設不勾，至少選一種。
    - 輸出位置：預設與原圖同層，可選依格式分資料夾。
    - 支援兩種模式：複製到目標資料夾、原地處理（來源可以是資料夾或圖片；原本另有「單一檔案」模式，2026-11-27 併入原地處理）。
    - WebP 沿用 `cpwebp.sh` 試轉挑選；AVIF 沿用 `convert_to_webp.sh` 固定參數（PNG q80 s3 yuv444、JPG q75 s4）。
- **UI 原型**（含深色模式；App 的色彩 token 與原型同名，原型改色時可直接對照）：[設計畫布](https://claude.ai/artifact/ARSSx768jptCXx5vj9pcC3)（設定、轉檔中、報告三個畫面，另有 WebP + AVIF 雙格式的轉檔中與報告、1b／1c 開始前確認對話框，以及 1d 進階設定的 AVIF 品質搜尋；可點擊，只有自己的帳號看得到）。數字是範例資料。
- **參考腳本只在原本那台 Mac**：`~/Desktop/cmd/cpwebp.sh`、`~/Desktop/cmd/convert_to_webp.sh`。需要的邏輯已整理在本文件的「現有腳本功能盤點」與「AVIF 參數」，別台裝置沒有腳本也能接續。

---

## M0 實測結果（2026-11-27）

用 `cargo run --release --example probe` 拿 3 張本機圖片，每組試轉參數分別跑 Rust 版與 cwebp 1.6.0（Intel Mac，8 核）。

| 圖 | 結果 |
|---|---|
| 1280×720 PNG 截圖（不透明） | 8 組參數體積與 cwebp **逐 byte 相同**；PSNR 差 ≤ 0.05 dB |
| 1104×668 PNG（透明） | 8 組參數體積逐 byte 相同；PSNR 差 ≤ 0.01 dB |
| 1200×675 JPG | 體積差 +94 到 +1052 B（lossy）、−9700 B（near_lossless）；PSNR 差 ≤ 0.06 dB |

- **參數都設得到**：`quality`、`method`、`use_sharp_yuv`、`near_lossless`、`WebPConfigLosslessPreset` 皆由 `libwebp-sys` 0.14.4 開放。
- **JPG 有差異的原因（推論，未驗證）**：Rust 版用 `image` crate（zune-jpeg）解碼，cwebp 用 libjpeg，兩者解出的像素略有不同。PNG 解碼結果一致，所以 PNG 完全相同。
- **耗時**：單組試轉 Rust 版普遍比 cwebp 快 10% 到 40%（例如 PNG 無損 2249 ms 對 2522 ms），與「編碼本身一樣快、省在固定開銷」的推論相符。只量一次，沒有重複取平均。
- **新發現（腳本本來就有）**：透明 PNG 用有損參數時，PSNR 只有 18 dB 左右（cwebp 也一樣），因為完全透明像素底下的 RGB 被編碼器改掉了，卻仍算進 PSNR。結果是透明圖幾乎都只會選到無損或近無損。2026-11-27 已改成「兩邊都完全透明的像素不計 RGB」（alpha 仍計），透明圖的分數因此比 cwebp 高、挑選結果可能與腳本不同；要回到腳本行為，改 `metrics::psnr_rgba` 即可。

## M1.5 實測結果（2026-11-27）

用 `cargo run --release --example probe_avif` 比對桌面版與 avifenc 1.4.2（aom 3.15.0），參數照 `convert_to_webp.sh`。兩邊的 PSNR 都用桌面版的解碼器解回 RGBA 再算，分數可直接比。Intel Mac 8 核，桌面版單張用 8 執行緒、avifenc 用 `-j all`。

| 圖 | 參數 | 桌面版 B | avifenc B | avifenc 去中繼資料 B | PSNR（桌面／avifenc） |
|---|---|---|---|---|---|
| 1408×736 PNG | q80 s3 444 | 187643 | 187643 | 187643 | 41.54／41.54 |
| 1200×240 PNG | q80 s3 444 | 50322 | 51259 | 50322 | 42.99／42.99 |
| 519×255 PNG（透明） | q80 s3 444 | 14350 | 14350 | 14350 | 44.40／44.40 |
| 1408×736 JPG（4:2:0） | q75 s4 420 | 168089 | 169976 | 169839 | 41.24／41.63 |
| 1350×466 JPG（4:4:4） | q75 s4 444 | 47470 | 47884 | 47884 | 45.39／45.64 |
| 其他 4 張小 JPG | q75 s4 444 | 差 −88 到 +46 B | | | 差 ≤ 0.8 dB |

- **PNG 與 avifenc 逐 byte 相同**（扣掉 avifenc 會帶的 ICC／EXIF／XMP）。
- **JPG 有約 1% 的差異**：avifenc 會直接拷貝 JPG 內部的 YUV 資料，不經 RGB（它自己印出 `Directly copied JPEG pixel data`）；桌面版是解成 RGB 再轉 YUV，多一次轉換，PSNR 低 0.2 到 0.8 dB。
- **色彩取樣 auto 與 avifenc 一致**：JPG 讀 SOF 標記沿用原檔的取樣（4:2:0、4:4:4 都實測過），灰階 PNG 用 400，其他用 444。
- **耗時**：與 avifenc 相當（大 PNG 3.3 s 對 4.4 s，含 avifenc 的行程啟動與解碼），只量一次。
- **編碼器選擇**：`libavif-sys` 0.18（libavif 1.4.2），關掉預設的 rav1e、只開 `codec-aom`，aom 同時負責編碼與解碼，不需要 meson／dav1d。要 cmake 與 nasm 才編得起來，首次編譯約 2.5 分鐘。ravif 沒有實測（與 avifenc 不同編碼器，無法比對，且算 PSNR 還要另一個解碼器）。
- **與 avifenc 一致的預設**：透明通道品質＝色彩品質、自動切 tile、BT.601、full range、8-bit。
- **不帶中繼資料**：桌面版不複製 ICC／EXIF／XMP（WebP 也沒有），體積略小，但有 ICC 的圖顏色可能有差，列入待確認。

## AVIF 品質搜尋實測（2026-11-27）

用 `cargo run --release --example probe_avif_search` 比較固定參數與品質搜尋（範圍 50 到 95），10 張本機圖（截圖、插畫、照片），Intel Mac 8 核、單張 8 執行緒，只量一次。

| 圖 | 原圖 B | 固定：參數／B／PSNR／ms | 搜尋：參數／B／PSNR／ms | 次數 |
|---|---|---|---|---|
| 插畫 PNG 1 | 856555 | q80／145298／43.36／6160 | q70／114366／41.31／21931 | 4 |
| 插畫 PNG 2 | 1084461 | q80／160281／43.87／5384 | q65／109223／40.72／19139 | 4 |
| 標誌 PNG | 61538 | q80／24176／55.44／4915 | q50／17183／50.17／14825 | 4 |
| 插畫 PNG 3 | 163817 | q80／31365／**39.53**／913 | q85／34913／40.42／3463 | 4 |
| 照片 JPG 1 | 144643 | q75／132808／42.95／742 | q70／124363／41.78／3750 | 4 |
| 照片 JPG 2 | 81746 | q75／64409／46.88／1154 | q50／34898／40.04／4634 | 4 |
| 照片 JPG 3 | 122803 | q75／112286／44.38／814 | q60／84431／40.64／2835 | 3 |
| 網頁橫幅 PNG | 139643 | q80／18720／41.55／1250 | q70／13867／40.22／3711 | 4 |
| 大照片 JPG | 2648478 | q75／1974680／47.47／16191 | q50／773095／40.20／75390 | 4 |
| 網頁截圖 PNG | 58706 | q80／15894／54.66／1974 | q50／10596／48.05／7991 | 4 |

- **編碼次數**：每張 3 到 4 次，與規劃預估相符；耗時約固定參數的 3.5 到 4.5 倍。
- **體積**：10 張中 9 張比固定參數小 6% 到 61%（照片與畫質餘裕大的圖省最多）；1 張固定參數只有 39.53 dB（Tier 35），搜尋改用 q85 達到 Tier 40，體積大 11%。
- **品質 50 是下限**：3 張在 q50 仍有 48 dB 以上，範圍放寬到更低還能再小，但預設先維持 50，避免低品質時的色塊；使用者可在進階設定調整。

## 細搜尋實測（2026-11-30）

用 `cargo run --release --example probe_fine_search -- [--avif] 圖...` 在同一批圖上比較舊、新挑選方式，畫質下限 40 dB 都開啟。Intel Mac 8 核，只量一次。

WebP（舊：q80～q100 加近無損；新：q50～q100 整數二分）：

| 圖 | 原圖 B | 舊：參數／B／PSNR／ms | 新：參數／B／PSNR／ms | 差 |
|---|---|---|---|---|
| 網頁設計稿 JPG 1（2250×4872） | 666063 | q80／203028／44.18／23933 | q50／136480／41.18／23336 | −32.8% |
| 網頁設計稿 JPG 2 | 417721 | q80／136478／47.03／20735 | q50／95192／43.62／21948 | −30.3% |
| 網頁設計稿 JPG 3 | 753618 | q80／218366／44.43／23146 | q50／144042／41.31／23722 | −34.0% |
| 網頁設計稿 JPG 4 | 811731 | q80／243414／42.66／24003 | q51／170932／40.08／25101 | −29.8% |
| 5 張 PNG（插圖、圖表、圖示、截圖） | — | 全部 lossless | 全部 lossless | 0% |

- **JPG 小 30% 到 34%**，耗時與舊方式相當（8 次對 7 次編碼，但低品質編得比較快）。
- **4 張中 3 張停在下限 q50**，PSNR 仍有 41 到 43.6 dB，下限再放低還能更小。
- **PNG 沒有變化**：無損比原圖小就直接採用（「PNG 的 WebP 優先無損」），有損搜尋根本沒跑到。

AVIF 品質搜尋（50 到 95，舊每 5 一級、新每 1 一級），3 張 PNG：

| 圖 | 原圖 B | 舊：參數／B／PSNR／ms | 新：參數／B／PSNR／ms |
|---|---|---|---|
| 圖示 PNG | 91751 | q85／18595／40.18／1938 | q85／18595／40.18／2397 |
| 截圖 PNG 1 | 242950 | q50／52880／40.07／10540 | q51／52880／40.07／16482 |
| 截圖 PNG 2 | 199259 | q50／30050／41.54／9639 | q51／30050／41.54／22740 |

- **3 張都沒有變小**，耗時多 25% 到 140%（6 次對 4 次編碼）。q50 與 q51 體積逐 byte 相同：libavif 把品質 0～100 對到 aom 的 64 級量化，相鄰整數常落在同一級，每 1 一級比實際能分辨的還細。
- 樣本只有 3 張 PNG，照片類的 JPG 沒量（2250×4872 的 AVIF 單次編碼太久）。

## 速度實測（2026-11-30）

使用者反映大量轉檔太慢。用 `cargo run --release --example probe_speed -- --avif 圖...` 比較 WebP 現行流程與幾種加速做法；PNG 無損各等級另用 `probe_lossless_z`。Intel Mac（i5-8279U，8 執行緒），每張單執行緒依序跑，只量一次。畫質下限 40 dB 都開啟，37 張全部達標。

測試圖（使用者沒有提供樣本，自行組成）：Kodak 標準測試集 24 張（768×512，12 張保留 PNG、12 張轉 JPG q90）、系統桌布 JPG 5 張（4 張 1920×1080、1 張 3840×2160）、系統圖示／素材 PNG 5 張（多數帶透明）、Chrome 截圖 3 張（文件頁面，2880×1800）。

| 做法 | 總耗時 | 相對現行 | 總體積 | 體積差 |
|---|---|---|---|---|
| 現行（PNG `-z 9`，JPG 也試近無損） | 322 s | 100% | 10.34 MB | — |
| 有損搜尋改 `-m 4`，找到的品質再用 `-m 6` 編一次並驗證 | 305 s | 95% | 10.34 MB | 0 |
| 同上但 `-m 2` | 298 s | 93% | 10.50 MB | +1.5% |
| JPG 不試近無損 | 241 s | 75% | 10.34 MB | 0 |
| JPG 不試近無損＋PNG 無損 `-z 6` | 52 s | 16% | 10.89 MB | +5.3% |

PNG 無損各等級（20 張 PNG）：

| 等級 | 總體積 | 總耗時 |
|---|---|---|
| `-z 5` | 8.49 MB | 7 s |
| `-z 6` | 8.39 MB | 8 s |
| `-z 7` | 8.34 MB | 10 s |
| `-z 8` | 8.28 MB | 17 s |
| `-z 9` | 7.84 MB | 182 s |

- **慢在兩個幾乎沒效益的步驟，不在品質搜尋**：有損搜尋改用快速 method 只省 5%，不做。
- **JPG 的近無損佔 JPG 耗時約 2/3（126 s 中 83 s），17 張一次都沒被選中**（照片用近無損遠大於 40 dB 的有損）。拿掉後體積逐 byte 不變。
- **PNG 無損 `-z 9` 一張 768×512 照片要約 16 s**，`-z 6` 約 0.8 s。`-z 9` 的體積優勢集中在漸層背景的截圖（447 KB 對 `-z 6` 的 875 KB）；扣掉那張，`-z 9` 只比 `-z 8` 小 0.5%，一般圖比 `-z 6` 小 1%～2%。
- AVIF 固定參數（預設關閉）：速度從 s3／s4 改 s6 快 6 到 12 倍，體積約 +2%；未改。
- 樣本不是使用者的實際圖；漸層、大色塊截圖多的話，`-z 6` 的體積代價會比上表高。

## M5 打包結果（2026-11-27）

`pnpm build`（`tauri build --target universal-apple-darwin`，原名 `pnpm build:mac`）在 Intel Mac（macOS 15.7、SDK 26.1）上建置，兩種架構各編一次，共約 10 分鐘。

| 項目 | 結果 |
|---|---|
| 產物 | `cpwebp_0.1.0_universal.dmg` 9.4 MB；`cpwebp.app` 23.5 MB（只打包本機架構時 dmg 5.3 MB、App 14 MB） |
| 架構 | x86_64 + arm64（`lipo -info`） |
| 動態連結 | 只有 `/System/Library` 與 `/usr/lib` 的系統框架（`otool -L`），libwebp、libavif、libaom 全部靜態連結 |
| 最低系統版本 | x86_64 10.15、arm64 11.0（Apple Silicon 本來就從 11.0 起） |
| 簽章 | ad-hoc（`signingIdentity: "-"`，含 hardened runtime 旗標），`codesign --verify --deep --strict` 通過；未公證 |
| 冒煙測試 | 掛載 dmg（內含 App 與「應用程式」捷徑），直接執行 App 6 秒內沒有結束；`hdiutil verify` 通過 |

- **最低系統版本要另外鎖**：第一次打包時，cmake 編的 libaom 物件檔最低版本是 26.1（跟著 SDK），Rust 與 libwebp 是 10.13，混在一起在較舊的 macOS 上可能出問題。改在 `src-tauri/.cargo/config.toml` 設 `MACOSX_DEPLOYMENT_TARGET = "10.15"`（cmake 會讀這個環境變數），`tauri.conf.json` 的 `minimumSystemVersion` 同步改 10.15（Tauri 2 支援的最低版本）。
- **簽章**：沒有簽章的 arm64 程式在 Apple Silicon 上完全不能執行，所以至少要 ad-hoc。ad-hoc 不能通過 Gatekeeper，別台 Mac 下載後第一次開要右鍵「打開」或在「隱私權與安全性」允許；顯示「已損毀」時用 `xattr -cr`。要免除這一步需要 Apple Developer ID（年費）加公證。
- **未驗證**：在另一台 Mac（特別是 Apple Silicon 與 10.15 到 13）實際安裝與轉檔，完成標準尚未達成；本機只能確認 App 能啟動，真視窗內的流程同樣還沒人工點過。
- **打包目標**：`bundle.targets` 從 `all` 改成 `app`、`dmg`。

## 實作與規劃的差異

- **暫存檔**：沒有用「每個工作一個暫存資料夾」，改成寫到輸出檔同資料夾的隱藏檔 `.<檔名>.cpwebp-<pid>-<流水號>.tmp` 再 `rename`。原因：暫存資料夾若在別的磁碟（例如外接硬碟），`rename` 會失敗。流水號一樣能避免撞名。
- **試轉結果不寫暫存檔**：編碼結果留在記憶體，只有選中的那份寫出，已知問題 1 從根本消失（有測試）。
- **撞名規則**：同資料夾內去副檔名同名的轉檔項目，依檔名排序第一個用 `name.webp`，其餘改 `name.原副檔名.webp`。原圖旁已有的同名 `.webp`／`.avif` 不算撞名，視為這張圖之前的輸出（2026-11-27 改，原本會讓輸出改用長檔名）。
- **跳過已轉過的圖**（進階設定，預設開，`JobOptions.skipConverted`）：某格式的輸出位置已有檔案、同批複製會帶過去，或原圖旁已有同名輸出（掃描的 `existingOutputs`），該格式就不轉也不覆寫；每種選取格式都有的圖整張跳過，`jobStarted.skipped`、預檢的 `skippedCount` 回報張數，進度數字只算要轉的。`run` 與 `preflight` 共用 `plan_converts`。設定頁只看得到原圖旁的輸出，目標資料夾裡已有的要到預檢才算出來。全部都轉過時預檢回報錯誤、不能開始。關閉後行為同以前（覆寫並在預檢列出）。
- **複製模式**：目標資料夾不能放在來源裡面（會被下次掃描掃到），直接擋下。
- **原檔處理**：只有原地模式可勾「刪除原圖」；複製模式一律保留目標內的原圖副本（腳本會刪）。
- **畫質下限 40 dB**（2026-11-30，進階設定「畫質未達 40 dB 時」，`JobOptions.belowFloor`）：腳本的 40 dB 只是「優先、早停」，都沒達到時仍會輸出 Tier 35、30 甚至更低的結果（`convert_to_webp.sh` 則完全不量畫質）。桌面版的下限一律生效，寫出的檔案一定 ≥ 40 dB；原本的第三個選項 `allow`（同腳本照樣輸出）已拿掉（同日，使用者要求「最少一定要 ≥ 40 dB」）。二選一：
    - `lossless`（預設，前後端相同）：未達 Tier 40 的結果不參與挑選；全部未達標時改用數學無損再編一次（WebP 依「WebP 無損壓縮」設定用 `-z 6` 或 `-z 9`；AVIF 4:4:4、identity 矩陣、q100、速度沿用固定參數，`avif::encode_lossless`）。無損結果比原圖大時算「體積變大」，再照「比原圖大時」設定處理。
    - `keepOriginal`：全部未達標時不寫出，狀態 `belowFloor`（報告顯示「未達 40 dB」，附上最好那份的分數），原地模式也不會刪原圖。
    - 規則在 `select.rs` 的 `Picker`（`floor` 參數），WebP 試轉與 AVIF 固定參數、品質搜尋共用。PNG 的 WebP 因為試轉裡有無損（一定到 Tier 40），不會觸發；主要影響 JPG 與 AVIF。
- **WebP 不早停，取 Tier 40 裡最小的**（2026-11-30）：腳本依序試，第一個到 Tier 40 就停，常停在 lossy 90，更小、也到 40 dB 的 85、80 沒機會試到。桌面版每組參數都試完，再照原本的挑選規則選（比原圖小者中 Tier 最高、同 Tier 最小），所以結果是 Tier 40 裡體積最小的那份。AVIF 品質搜尋本來就不早停，不受影響。
- **WebP 有損改成整數品質二分搜尋**（2026-11-30，`webp::search_plan`）：腳本只試 q80／85／90／95／100，間隔 5、而且不試 80 以下。改成在 q50 到 q100 的每個整數品質上二分（`select::bisect_into`），找 PSNR ≥ 40 的最低品質，最多 6 次；PNG 先試無損、最後仍試 near_95、near_90，三段共用同一個 `Picker` 一起挑。JPG 不試近無損（同日，見「速度實測」），每張最多 6 次編碼；PNG 最多 9 次。下限 50 與 AVIF 搜尋預設相同。`script_trials` 保留給 probe 與腳本比對。實測見「細搜尋實測」。
- **WebP 近無損改成等級二分，JPG 未達標時補跑**（2026-11-30，`webp::NEAR_LOSSLESS_LEVELS`、`SearchPlan.near_always`、`Picker::has_smaller`）：WebP 有損固定 4:2:0，4:4:4 的 JPG 配彩色細字時 q100 也到不了 40 dB（`footer_bg.jpg` 1100×293：q50～q100 只有 33.6～37.6 dB），原本直接改用無損，輸出 138,560 B，是原圖 79,098 B 的 175%。改成有損搜尋後，若沒有「比原圖小且 ≥ 40 dB」的結果，先在近無損 0、20、40、60、80 上二分（最多 3 次），仍不行才用無損；同一張圖改為 near_20，74,254 B（93.9%）、42.64 dB。libwebp 只取 `level / 20`，0～19、20～39……各為同一級（實測 20、30、39 逐 byte 相同），所以每級只取一個；原本 PNG 的 near_95、near_90 其實同一級，白編一次，改成 PNG 一律跑同樣的等級二分（最多 3 次，原本 2 次）。JPG 平常不受影響，仍最多 6 次；補跑時進度總數跟著加。量測用 `probe_options`（掃 sns、sharp_yuv、autofilter、近無損各級、AVIF 4:2:0／4:4:4）：`sns_strength` 0 與 autofilter 都沒幫助，關掉 sharp_yuv 上限降到 36.3 dB；AVIF auto 取樣為 4:4:4，q75 即有 40.8 dB，強制 4:2:0 也卡在 36.5 dB。
- **WebP 無損壓縮力度**（2026-11-30，進階設定「WebP 無損壓縮」，`JobOptions.webpLossless`，`webp::LosslessEffort`）：`balanced`（預設，`-lossless -z 6`）或 `smallest`（`-z 9`，同腳本）。用在 PNG 的第一組試轉與未達 40 dB 時改用的無損。試轉名稱改為 `lossless_z6`／`lossless_z9`，報告顯示「無損 z6」；`script_trials` 仍叫 `lossless`（`-z 9`）。原因與數據見「速度實測」。
- **PNG 的 WebP 優先無損**（2026-11-30）：無損比原圖小（且到 Tier 40）就直接用無損，不再試其他參數（`job.rs` 的 `select_format`，原本的 `select_preferring` 已拿掉）；無損比原圖大時，才照上一條比 near_lossless 與有損。原因：PNG 多是截圖、介面、文字，WebP 有損一定是 4:2:0，紅、藍細字邊緣會糊，PSNR 對這種局部失真不敏感。AVIF 沒有這條規則，仍用固定參數或品質搜尋。
- **保留 ICC 色彩描述檔**（2026-11-30）：原圖（PNG iCCP、JPG APP2）有 RGB 描述檔時原樣嵌入輸出，WebP 用 libwebp mux 加 `ICCP` chunk（同 cwebp `-metadata icc`），AVIF 用 `avifImageSetProfileICC`（同 avifenc）。沒有的話 Display P3 等廣色域圖會被當成 sRGB 顯示、顏色變淡，而 PSNR 只比像素數值抓不到。灰階、CMYK 描述檔不保留（解碼後已是 RGB 像素）；AVIF 灰階 400 不嵌入。試轉時就嵌入，挑選比較的體積已含描述檔。EXIF、XMP 仍不複製。報告的比對畫面（`preview.rs` 轉 PNG）沒有帶描述檔，新舊圖都以 sRGB 顯示。
- **PSNR 只算實際比對的通道**（2026-11-30，`metrics.rs` 的 `psnr_rgba`）：原本 RGBA 四通道一起平均，不透明圖（所有 JPG）的 alpha 恆為 255、誤差恆為 0，把誤差稀釋成 3/4，分數虛高約 1.25 dB（App 的 40 dB ≈ ffmpeg／ImageMagick 量 RGB 的 38.75 dB）。改成原圖與輸出都不透明時只平均 RGB；有透明度時仍比 RGBA，兩邊都完全透明的像素只比 alpha、也只算一個樣本。門檻實質變嚴，JPG 輸出會比以前大一些，Tier 分級與腳本不再逐值相同。
- **報告的試轉明細**（2026-11-30）：每筆結果多 `trials`（`TrialRecord`：名稱、體積、PSNR、Tier、錯誤），依執行順序記下這個格式跑過的每組試轉，含未達標改用無損的那次；不含編碼資料。報告「採用參數」欄可展開，列出每組的體積、佔原圖比例、畫質，以及為什麼採用或沒採用（採用／未達 40 dB／比原圖大／達標但比採用的大／失敗），判斷規則在 `format.ts` 的 `trialVerdict`，與 `select.rs` 一致。原圖解碼失敗時沒有試轉，不顯示展開。CSV 匯出不含明細。
- **報告比對新舊圖**（2026-11-30）：報告每列多一個「比對」（或在列上按兩下），開啟 `CompareViewer.vue`，有滑桿、並排、閃切（按住空白鍵看原圖）、差異（相減後放大）四種看法，縮放平移同步，↑ ↓ 依報告目前的篩選與排序換圖。兩種格式都有時可比 WebP ↔ AVIF。預覽不讓 WebView 直接讀檔，改由後端 `preview_image` 解碼後轉成 PNG（`preview.rs`）：最低系統版本 10.15 的 WebKit 不支援 WebP（11 起）與 AVIF（13 起），原圖也要和試轉一樣先套 EXIF 方向才對得齊。`FileResult` 新增 `sourcePath`、`sourceDeleted`；原圖已刪除且只有一種輸出、或輸出沒寫出的列，按鈕停用並寫出原因。設計見設計畫布的「4 新舊圖比對」。
- **輸入範圍**：第一版只轉 png／jpg／jpeg，與腳本相同；bmp、tiff 等延後。
- **兩種格式的檔名成對**：撞名規則對兩種格式一起算，`<picture>` 的兩個來源路徑才會一致。
- **一張圖只解碼一次**：選兩種格式時，同一份像素先跑 WebP 試轉、再編 AVIF；一張圖的所有格式完成後才送一次 `fileDone`（內含各格式的結果）。
- **AVIF 執行緒**：每張圖用 `核心數 ÷ 同時處理張數`（至少 1）。
- **原地刪原圖**：選兩種格式時，要兩種都真的寫出才刪原圖。
- **分格式資料夾名稱**：用 `webp/`、`avif/`，不是 `convert_to_webp.sh` 的 `webp_images/`、`avif_images/`。
- **預檢**：沒有獨立的預檢頁，改成按「開始轉檔」後跳出「開始前確認」對話框（後端 `preflight` command，與實際執行共用掃描與輸出路徑規則，不寫任何檔案）。內容：轉檔張數與大小、輸出檔數、複製數、輸出位置、會被覆寫的既有檔案（列前 5 個）、撞名組。目標已有同名檔時按鈕改成「覆寫並開始」；原地模式勾了刪除原圖時，要再勾「我了解」才能按「轉檔並刪除原圖」。
- **目標資料夾的建立時機**：原本檢查「目標在來源裡面」前就先建立目標資料夾，被擋下時會留下空資料夾；改成先用最近一層存在的上層 canonicalize 比對，通過才建立。
- **AVIF 品質搜尋**：在「最低到最高」的每個整數品質上二分（`SEARCH_STEP = 1`；2026-11-30 前是每 5 一級、50 到 95 共 10 級、最多 4 次），50 到 95 共 46 級，每張最多 6 次。速度與色彩取樣沿用固定參數（PNG s3 4:4:4、JPG s4 沿用原檔）。達標（Tier 40）往低找、未達標或編碼失敗往高找；試過的結果照共用的挑選規則選（不早停），所以找不到 Tier 40 時取 Tier 最高、同 Tier 最小的那份。範圍不合法時，預檢與開始都直接回報錯誤。進度事件的 `index／total` 為第幾次／最多幾次，畫面顯示「品質搜尋 2/6：q61 s3 4:4:4」。
- **報告**：兩種格式時，總計分格式各算一次（同一張原圖不重複加總），表格標出同一張圖較小的那份，依資料夾檢視的資料夾列改在備註列出各格式壓縮率。

---

## 使用者原始需求

- 把 `cpwebp.sh` 的內容做成桌面應用。
- 用 Tauri 開發，UI 用 Vue 3 + TS。
- 先規劃並記錄。
- 要的是腳本的功能，不必沿用 cwebp（2026-11-26 澄清）。
- 所有圖片都能轉成 AVIF 或 WebP（2026-11-26 澄清）。
- AVIF 參考 `~/Desktop/cmd/convert_to_webp.sh` 的做法（2026-11-26）。

---

## 現有腳本功能盤點

來源：`~/Desktop/cmd/cpwebp.sh`（2026-11-26 讀取）。

| 功能 | 腳本做法 | 桌面版對應 |
|---|---|---|
| 依賴檢查 | `command -v cwebp`，沒有就提示 `brew install webp` | libwebp 靜態連結進 App，不需使用者安裝 |
| 輸入 | 參數或 `read -p` 輸入來源 A、目標 B | 資料夾選擇器 + 拖放 |
| 模式判定 | B 留空或等於 A → 原地模式；否則複製模式 | 明確的模式切換，原地模式需二次確認 |
| 掃描 | `find` 11 種副檔名（png/jpg/jpeg/gif/svg/ico/webp/bmp/tiff/heic/avif） | Rust `walkdir`，副檔名清單可設定 |
| 複製 | `ditto` 保留目錄結構複製到 B | Rust `std::fs::copy` + 建立父目錄 |
| 轉檔對象 | 只轉 png/jpg/jpeg，只輸出 WebP | 擴充輸入格式，輸出可選 WebP／AVIF／兩者，見「輸出格式」 |
| 並行 | `xargs -P $(sysctl -n hw.ncpu)` 自我呼叫 `__worker` | Rust 工作池，並行數可調，預設 CPU 核心數 |
| 參數試轉 | 依序試 lossy 90/95/100/85/80、near_lossless 95/90；PNG 先試 `-lossless -z 9` | 同左，做成可編輯的「試轉策略」 |
| 畫質分級 | 用 `-print_psnr` 的 Total 值分 Tier：≥40（含 inf/99）、≥35、≥30、其他 0 | 分級門檻同左；PSNR 不透明圖只算 RGB，見「實作與規劃的差異」 |
| 挑選規則 | 體積比原圖小者中取 Tier 最高，同 Tier 取最小；拿到 Tier 40 就早停（**沒有下限**，都沒到 40 dB 時照樣輸出較低的） | 不早停，取 Tier 40 裡最小的；另可設畫質下限 40 dB，見「實作與規劃的差異」 |
| 保底 | 全部都比原圖大時，仍輸出最小的那個（強制轉 WebP 政策） | 同左，報告標記「體積增加」，可設定改為保留原檔 |
| 原檔處理 | `KEEP_ORIGINAL_IN_TARGET=false`：轉好後刪原圖 | 選項，預設不刪 |
| 報告 | `column -t` 排出：路徑、原始、WebP、減少、壓縮率、色彩狀態，加總計 | 可排序、可篩選的表格 + 總計卡片 + 匯出 CSV |

---

## 腳本已知問題（桌面版要修）

> [!WARNING] 這些是讀碼推論，尚未實測重現
> 第一版先寫測試把它們重現出來，再決定修法。

1. **暫存檔撞名**：暫存檔名是 `temp_try_${檔名}.webp`，放在 B 的根目錄（工作目錄）。不同子資料夾裡有同名圖（例如 `a/logo.png`、`b/logo.png`）並行處理時，會互相覆寫或刪掉對方的暫存檔。
2. **輸出撞名**：同資料夾有 `icon.png` 和 `icon.jpg` 時，兩者都輸出 `icon.webp`，後寫的蓋掉先寫的，報告卻列兩筆。
3. **原地模式會刪原檔**：原地模式下 `KEEP_ORIGINAL_IN_TARGET=false` 一樣生效，等於直接刪掉 A 裡的原始 PNG/JPG，沒有確認。
4. **失敗不回報**：worker 一律 `exit 0`，失敗只印一行文字，總結看不出失敗數量。
5. **複製模式會複製用不到的格式**：gif/svg/ico 等也複製過去，這是刻意的（保留完整圖檔資料夾），桌面版保留此行為但做成選項。
6. **路徑含 `|`**：報告以 `|` 分欄，檔名含 `|` 會讓表格錯位（桌面版改用結構化資料，自然解決）。

---

## 整體架構

```mermaid
flowchart LR
    subgraph UI["前端：Vue 3 + TS"]
        Setup["設定頁：選資料夾、模式、選項"]
        Progress["進度頁：總進度、逐檔狀態、取消"]
        Report["報告頁：表格、總計、匯出"]
    end
    subgraph Core["後端：Rust（Tauri 2）"]
        Cmd["Commands：scan / start / cancel"]
        Scanner["掃描與複製"]
        Pool["工作池（並行數 N）"]
        Encoder["試轉與挑選邏輯"]
    end
    Libwebp["libwebp（靜態連結）"]
    Libavif["libavif（靜態連結）"]
    Setup -->|invoke| Cmd
    Cmd --> Scanner --> Pool --> Encoder -->|FFI 呼叫| Libwebp
    Encoder -->|FFI 呼叫| Libavif
    Encoder -->|Channel 事件| Progress
    Pool -->|完成摘要| Report
```

### 關鍵決策

| 決策 | 選擇 | 理由 | 替代方案 |
|---|---|---|---|
| 轉檔引擎 | Rust 直接呼叫 libwebp（`libwebp-sys` 的進階 API `WebPConfig`），不用 sidecar | 原圖只解碼一次、編碼結果留在記憶體、PSNR 在程式內算，見下方「效能分析」 | 打包 `cwebp` 為 sidecar：與腳本結果最容易對照，留作 M1 的比對基準 |
| 邏輯放哪 | 全在 Rust | 檔案操作、並行、取消都在後端，前端只顯示 | 前端用 shell plugin 呼叫：權限面太大、難取消 |
| 並行模型 | `rayon` 執行緒池（放在 `spawn_blocking` 內），每檔一個工作；用 `AtomicBool` 取消旗標，每次試轉前檢查 | 編碼改在行程內，變成純 CPU 工作，適合 rayon | `tokio` + `Semaphore`：適合等子行程，用在 sidecar 方案 |
| 進度回傳 | Tauri 2 `Channel<ProgressEvent>` | 有序、一對一綁定單次工作 | 全域 `emit` 事件：多視窗時要自己過濾 |
| 暫存檔 | 每個工作建立專屬暫存資料夾，檔名用流水號 | 根治撞名問題 | 原地加後綴：仍可能撞 |
| 寫入 | 先寫暫存再 `rename` 到目的地 | 中途取消或當掉不會留下半個檔 | 直接寫：可能殘留壞檔 |
| 狀態管理 | Pinia（設定、目前工作、報告） | Vue 3 慣用 | 單純 `reactive`：頁面一多就亂 |
| 平台 | 先 macOS（arm64） | 與腳本一致 | libwebp 可跨平台編譯，之後加 Windows／Linux 主要是路徑與打包 |

### 效能分析：Rust 重寫快在哪

> [!WARNING] 以下是推論，尚未量測
> M1 要拿同一批圖，分別跑腳本和 Rust 版計時，數字以實測為準。

- **編碼本身不會變快**：耗時大頭是 libwebp 編碼（尤其 `-m 6`），cwebp 和 Rust 版呼叫的是同一套 C 程式庫。
- **真正省下的部分**：
    - **解碼只做一次**：腳本每試一組參數就重新讀檔、解碼一次 PNG/JPG，PNG 最多試 8 次。Rust 版解碼一次，8 次試轉共用同一份像素資料。
    - **不寫暫存檔**：編碼結果放在記憶體比大小，只有選中的那份才寫入磁碟。
    - **不開子行程**：腳本每次試轉要開 cwebp，另外還有 `echo`、`cut`、`sed`、`stat`、`awk` 等十幾個小行程，Rust 版全在同一個行程裡做。
    - **PSNR 在程式內算**：用 libwebp 的 `WebPPictureDistortion`，不用解析文字輸出。
- **預期效果**：大圖仍以編碼時間為主，整體大概只快一些；小圖多的資料夾，每張的固定開銷佔比高，差距會比較明顯。
- **參數對應**（`libwebp-sys` 是否都有開放出來，M0 要驗證）：
    - `-q`：`config.quality`
    - `-m 6`：`config.method`
    - `-sharp_yuv`：`config.use_sharp_yuv`
    - `-near_lossless N`：`config.near_lossless` 加 `lossless = 1`
    - `-lossless -z 9`：`WebPConfigLosslessPreset(&config, 9)`
- **解碼**：只轉 PNG/JPG，用 `image` crate 解碼。要注意 alpha 通道與 16-bit PNG 的處理是否與 cwebp 一致。
- **純 Rust 編碼器不適用**：`image-webp` 目前只支援無損編碼，做不出腳本的 lossy 試轉。

### 輸出格式：WebP／AVIF

> [!NOTE] 需求（2026-11-26 使用者澄清）
> 不是把 AVIF 轉成 WebP，而是所有圖片都能轉成 AVIF 或 WebP。

#### 格式選擇與輸出位置

- **輸出格式選項**：WebP、AVIF 兩個勾選框，預設只勾 WebP，AVIF 不勾（2026-11-26 決定）。選兩者時並排輸出 `icon.webp` 與 `icon.avif`，方便網頁用 `<picture>` 讓瀏覽器自己挑。
- **輸出位置**（2026-11-26 決定）：
    - **預設：與原圖同層**。複製模式在 B 裡保留原目錄結構，`img/a.png` 旁邊產生 `img/a.webp`、`img/a.avif`。網頁引用只要換副檔名，`<picture>` 的各個來源路徑也一致。
    - **選項：分格式資料夾**。輸出到 `B/webp/…`、`B/avif/…`，各自保留目錄結構，適合分開上傳 CDN。對應 `convert_to_webp.sh` 的 `webp_images`／`avif_images`（該腳本只處理最上層，不含子資料夾）。
- **圖片來源**（2026-11-26 決定支援，原為「單一檔案模式」，2026-11-27 併入原地處理）：拖一張或多張圖進來，不用選資料夾。原地處理時輸出到各自原圖所在資料夾（對應 `convert_to_webp.sh` 傳入檔案路徑時的行為），可勾刪除原圖，不支援分格式資料夾；複製到目標時轉出的檔寫進目標資料夾。
- **撞名檢查**：預檢要同時檢查 `.webp` 與 `.avif` 的輸出路徑。

#### 輸入範圍

「所有圖片」的建議定義：

| 輸入 | 第一版 | 理由 |
|---|---|---|
| png、jpg、jpeg | 轉 | 腳本原本就轉 |
| bmp、tiff | 轉 | `image` crate 可直接解碼 |
| webp、avif | 轉成另一種格式；同格式只在重壓後更小時才換 | 避免同格式重壓越壓越糊 |
| gif | 靜態才轉，動畫只複製 | 動畫轉檔要逐格處理，另案 |
| heic | 只複製 | 解碼要 libheif，授權與專利較複雜，另案 |
| svg、ico | 只複製 | svg 是向量圖，轉點陣會失真；ico 是 favicon 專用格式 |

#### AVIF 編碼器候選

M0 實測決定：

| 候選 | 優點 | 缺點 |
|---|---|---|
| libavif（C，經 Rust binding，搭配 aom 或 SVT-AV1） | 同一套程式庫可編碼也可解碼、支援無損、速度選項多 | 要編譯 C 依賴（cmake、nasm），打包較麻煩 |
| `ravif`（純 Rust，底層 rav1e） | 好建置、好打包 | 據了解不支援無損（待驗證）；要算 PSNR 還得另外找 AVIF 解碼器 |

建議先試 libavif：挑選需要「編碼後解碼回來算 PSNR」，一套程式庫兩件事都能做。

#### AVIF 參數（參考 `convert_to_webp.sh`）

來源：`~/Desktop/cmd/convert_to_webp.sh`（2026-11-26 讀取）。libavif 對應欄待 M0 驗證。

| 輸入 | 腳本指令 | 意思 | libavif 對應 |
|---|---|---|---|
| PNG | `avifenc -j all -s 3 -q 80 --yuv 444` | 視覺無損：保留全部色彩取樣，品質 80，速度 3（較慢、較小） | `encoder->quality = 80`、`encoder->speed = 3`、`image->yuvFormat = AVIF_PIXEL_FORMAT_YUV444` |
| JPG／JPEG | `avifenc -j all -s 4 -q 75` | 高畫質有損，品質 75，速度 4；色彩取樣用 avifenc 預設 | `quality = 75`、`speed = 4`，色彩取樣預設值待查 |

- **預設策略為「固定參數」**：照上表每張只編碼一次，不做試轉搜尋。原因是 AVIF 編碼慢，而且這組參數是使用者已經在用的設定。
- **品質搜尋為選用**：進階設定可改成「品質二分搜尋」，找出 PSNR ≥ 40 的最小檔，預估每張 3 到 4 次編碼（次數待實測）。
- **固定參數也算 PSNR**：編完仍解碼回來算分數與 Tier，報告才有畫質欄；「比原圖大」的保底規則照樣套用。
- **執行緒不要疊加**：腳本的 `-j all` 讓單張圖用滿所有核心，但桌面版已經同時處理 N 張圖。每張 AVIF 的 `maxThreads` 要壓低（例如 `核心數 / 並行數`），否則執行緒數會變成 N × 核心數，反而變慢。

#### 兩格式共用規則

- **WebP 仍用 `cpwebp.sh` 的試轉邏輯**：`convert_to_webp.sh` 的 WebP 是固定參數（PNG `-lossless -z 9`、JPG `-q 100 -m 6`），等於 cpwebp 試轉清單裡的其中兩組，cpwebp 的挑選結果不會比它差。
- **畫質指標統一**：兩種格式都改成「解碼輸出檔、與原圖逐像素比對」自己算 PSNR，不用各家程式庫的內建數字，報告裡 WebP 和 AVIF 的分數才能直接比較。Tier 與挑選規則兩種格式共用。

---

## 後端介面草案（Rust ↔ 前端）

```ts
// 前端型別（與 Rust struct 用 serde camelCase 對齊）
type Mode = 'copy' | 'inPlace'   // inPlace＋圖片來源：輸出到各自原圖旁
type OutputFormat = 'webp' | 'avif'

interface JobOptions {
    source: string | string[]      // 資料夾，或圖片清單
    target: string | null          // inPlace 時為 null
    mode: Mode
    concurrency: number            // 預設 CPU 核心數
    keepOriginal: boolean          // 預設 true
    copyExtensions: string[]       // 複製模式要帶過去的格式
    convertExtensions: string[]    // 預設 ['png','jpg','jpeg','bmp','tiff','webp','avif','gif']
    outputFormats: OutputFormat[]  // 預設 ['webp']，至少選一個
    webpTrials: Trial[]            // WebP 試轉策略，預設同腳本
    avifStrategy:                  // 預設 fixed，參數來自 convert_to_webp.sh
        | { kind: 'fixed' }        // 實作：參數固定為腳本值，不開放修改
        | { kind: 'search'; minQuality: number; maxQuality: number } // 實作：速度沿用固定參數
    outputLayout: 'sideBySide' | 'perFormatFolder' // 與原圖同層，或分到 webp_images／avif_images
    whenLarger: 'forceOutput' | 'keepOriginal' // 腳本行為為 forceOutput
}

interface Trial { name: string; args: string[]; pngOnly?: boolean }
interface AvifParams { quality: number; speed: number; yuv: '444' | '422' | '420' | 'auto' }
// 預設：png = { quality: 80, speed: 3, yuv: '444' }；jpg = { quality: 75, speed: 4, yuv: 'auto' }

// commands
scanFolder(source: string, exts: string[]): Promise<{ total: number; convertible: number; bytes: number }>
preflight(options: JobOptions): Promise<Preflight>   // 實作：開始前確認，算出覆寫、撞名、刪原圖數，不寫檔
startJob(options: JobOptions, onEvent: Channel<ProgressEvent>): Promise<JobId>
cancelJob(id: JobId): Promise<void>
exportReport(id: JobId, path: string): Promise<void>   // CSV

// 事件
type ProgressEvent =
    | { kind: 'copyProgress'; done: number; total: number }
    | { kind: 'fileStarted'; path: string }
    | { kind: 'fileDone'; result: FileResult }
    | { kind: 'jobDone'; summary: Summary }

interface FileResult {
    path: string                   // 相對路徑（原圖）
    format: OutputFormat           // 選兩者時，同一張圖會有兩筆
    status: 'ok' | 'larger' | 'failed' | 'skipped'
    origBytes: number
    outBytes: number | null
    psnr: number | 'inf' | null
    tier: 0 | 30 | 35 | 40
    trial: string | null           // 最後採用哪組參數（AVIF 為品質值）
    error?: string
}
```

---

## 前端畫面規劃

1. **設定頁**
    - 來源、目標資料夾（`@tauri-apps/plugin-dialog`，支援拖放）。
    - 模式：複製／原地；選原地時顯示紅色警示，「刪除原檔」需勾選確認。
    - 輸出格式：WebP、AVIF 勾選框，預設只勾 WebP，至少留一個。
    - 輸出結構（原「輸出位置」，改名以免誤會成另一個路徑；範例前綴顯示目標或來源資料夾名）：與原圖同層（預設）／分格式資料夾，只決定目標（或來源）資料夾內的排列。
    - 拖入單張或多張圖時處理模式不變：「複製到目標」把轉出的檔寫進目標資料夾（相對於所有圖片的共同上層資料夾保留結構，不複製原圖）；「原地處理」輸出到各自原圖旁，可勾刪除原圖，「依格式分資料夾」停用。
    - 來源列有「清除」可回到尚未選擇；報告頁的「再轉一批」回設定頁時也會清除來源（其他設定保留）；來源是圖片時清單每列有 × 可移除單張圖（重新掃描以重算撞名，移光等同清除）。
    - 進階（收合）：並行數、WebP 試轉策略、AVIF 品質範圍與速度（可排序、增刪）、體積變大時的處理方式。
    - 「預檢」：顯示將處理幾張、總大小、會不會撞名。
2. **進度頁**
    - 總進度條、已省下容量即時累計、目前處理中的檔案。
    - 失敗清單即時出現；取消按鈕。
3. **報告頁**
    - 表格欄位同腳本：路徑、原始、輸出大小、減少、壓縮率、色彩狀態，另加「格式」「採用參數」「狀態」。選兩者時並列 WebP 與 AVIF 大小，標出較小的一個。
    - 依欄位排序、依狀態篩選、點路徑在 Finder 顯示（`plugin-opener`）。
    - 總計卡片與匯出 CSV。

---

## 專案結構草案

```text
cpwebp-desktop/
├── src/                      # Vue 3 + TS
│   ├── views/                # SetupView / ProgressView / ReportView
│   ├── components/
│   ├── stores/job.ts         # Pinia
│   ├── api/tauri.ts          # invoke 與型別包裝
│   └── utils/format.ts       # formatSize（對應腳本 format_size）
├── src-tauri/
│   ├── src/
│   │   ├── commands.rs
│   │   ├── scanner.rs        # 掃描、複製
│   │   ├── encoders/
│   │   │   ├── webp.rs       # libwebp 試轉
│   │   │   └── avif.rs       # libavif 固定參數／品質搜尋
│   │   ├── metrics.rs        # 解碼輸出檔、算 PSNR、Tier
│   │   ├── select.rs         # 挑選與保底規則（兩格式共用）
│   │   ├── job.rs            # 工作池、取消、事件
│   │   └── report.rs         # CSV 匯出
│   └── tauri.conf.json
└── tests/fixtures/           # 測試用圖（含同名、透明 PNG、極小圖）
```

---

## 里程碑

| 階段 | 內容 | 完成標準 |
|---|---|---|
| M0 鷹架 | `pnpm create tauri-app`（Vue + TS）、Pinia、接上 `libwebp-sys` | 用 Rust 把一張 PNG 編成 WebP 並算出 PSNR；確認上述參數都設得到 |
| M1 核心邏輯（WebP） | `encoders/webp.rs`、`metrics.rs`、`select.rs`：解碼一次、記憶體內試轉、PSNR、Tier、挑選、保底 | 單元測試覆蓋挑選規則；同一批圖與腳本比對，PSNR 與體積差距在可接受範圍；附兩者耗時 |
| M1.5 AVIF | 實測 libavif 與 ravif、擇一接上；`encoders/avif.rs` 先做固定參數，再做選用的品質搜尋 | 同一批圖分別用 `convert_to_webp.sh` 與桌面版產出 AVIF，比對體積與 PSNR；附耗時 |
| M2 工作流程 | 掃描、複製、工作池、取消、暫存與原子寫入 | 已知問題 1、2 有測試且通過；取消後無殘留暫存檔 |
| M3 UI | 三個頁面、進度事件、報告表格 | 能完整跑完一批圖並看到報告 |
| M4 安全與體驗 | 原地模式確認、預檢、撞名提示、匯出 CSV | 已知問題 3、4 修掉（2026-11-27 完成：3 由預設不刪＋刪除需二次確認處理，4 由報告的失敗狀態處理） |
| M5 打包 | `tauri build` 產出 .dmg，簽章視需要 | 在另一台沒裝 webp、libavif 的 Mac 上能跑（2026-11-27 已產出 Universal .dmg、ad-hoc 簽章，另一台 Mac 的驗收未做） |

---

## 待確認

- [ ] 原檔預設保留還是刪除？（腳本預設刪除，規劃預設保留）
- [ ] 體積變大時，預設仍強制輸出 WebP（腳本行為）還是保留原檔？
- [ ] 只做 macOS，還是之後要 Windows？（影響路徑處理與打包）
- [ ] 要不要申請 Apple Developer ID 做正式簽章與公證？（目前 ad-hoc，別台第一次開要右鍵「打開」）
- [x] 專案程式碼放哪個資料夾、是否要放 git？→ `~/Documents/myCode/cpwebp-desktop`，已 commit（2026-11-27，`29cc01c`）
- [ ] 試轉策略要不要開放給使用者編輯，還是固定同腳本？
- [ ] 輸入範圍照上方「輸出格式」的建議表，還是要調整？（特別是 heic、動畫 gif）
- [x] 輸出格式預設選哪個？→ 預設只勾 WebP，AVIF 預設不勾，可自行勾選（2026-11-26 決定，取代先前「兩者都勾」）
- [x] 輸出位置 → 預設與原圖同層，分格式資料夾為選項（2026-11-26 決定）
- [x] 要不要支援單一檔案模式？→ 要支援（2026-11-26 決定）
- [x] 專案名稱要不要從 cpwebp 改掉？→ App 名稱改為 Pixsift（pixel＋sift，篩出最佳的轉檔結果），並換上新圖示；bundle identifier、資料夾與 crate 名稱不動，避免既有設定（localStorage）遺失（2026-11-27 決定）
- [ ] 輸出撞名（如 `close.png` 與 `close.jpg`）怎麼處理？原型暫定後者改名為 `close.jpg.webp`
- [ ] 結果允許與腳本有些微差異嗎？（libwebp 版本或解碼方式不同，體積可能差幾個 byte）
    - 實測：PNG 完全相同，JPG 差幾十到幾千 byte，見「M0 實測結果」。
- [ ] 透明像素要不要排除在 PSNR 之外？（目前照腳本全部計入，透明圖有損參數幾乎選不到）
- [ ] AVIF 要不要帶原圖的 ICC 色彩描述檔？（avifenc 預設會帶；桌面版與 WebP 一樣不帶，廣色域圖顏色可能偏）
- [ ] JPG 轉 AVIF 要不要學 avifenc 直接拷貝 JPG 內部的 YUV？（可省一次色彩轉換，PSNR 約高 0.2 到 0.8 dB，但要換一個能輸出 YUV 的 JPG 解碼器）
- [ ] AVIF 品質搜尋的級距（2026-11-30 提出，見「細搜尋實測」）：目前每 1 一級，3 張 PNG 沒變小、耗時多 25% 到 140%，因為 libavif 把品質 0～100 對到 aom 的 64 級量化，相鄰整數常是同一級（q50、q51 逐 byte 相同）。選項：退回每 5 一級（最多 4 次，可能跳過剛好過 40 dB 的那級）、每 2 一級，或**依量化級去重再二分**（50～95 約 29 個不重複的級，最多 5 次，精度同每 1 一級）。建議：依量化級去重；預期效益不大，照片類 JPG 尚未實測。
- [ ] WebP 有損搜尋的下限要不要從 q50 降到 q40？（2026-11-30 提出）實測 4 張 JPG 有 3 張停在 q50、仍有 41～43.6 dB，降下限還能更小；q40～q100 共 61 級，二分最多仍是 6 次，時間幾乎不變。風險：PSNR 是整張平均，對文字邊緣、色塊等局部失真不敏感，設計稿的字多。建議：先用報告的「比對」看 q50 那幾張，文字邊緣可接受再降到 q40。
- [ ] PNG 的 WebP 要不要讓無損跟有損一起比體積？（2026-11-30 提出）目前無損比原圖小就直接採用，實測 5 張 PNG 都停在無損、有損搜尋沒跑到。建議：先維持。這批 PNG 多是截圖、圖表、圖示，無損已比原圖小 28%～80%；WebP 有損固定 4:2:0，紅、藍細字邊緣會糊，PSNR 量不出來。之後若有大量照片類 PNG（去背商品圖），再考慮「只有照片類 PNG 才跟有損比」。

---

## 討論紀錄

> 註：17:2x、17:3x 為事後校正，當時未查本機時間，只能確定落在該十分鐘內。

- 2026-11-26 17:15 [Claude Code] 建立規劃：轉檔引擎用 cwebp sidecar 以保持與腳本一致；邏輯全放 Rust；先做 macOS。
- 2026-11-26 17:2x [Claude Code] 使用者澄清：要的是腳本的功能，不必沿用 cwebp。改為 Rust 直接呼叫 libwebp，cwebp 只留作比對基準。效能預估：編碼本身一樣快，省在只解碼一次、不寫暫存檔、不開子行程，實際差距待 M1 量測。
- 2026-11-26 17:2x [Claude Code] 使用者澄清：所有圖片都能轉成 AVIF 或 WebP（不是 AVIF 轉 WebP）。新增輸出格式選項（WebP／AVIF／兩者）、擴充輸入範圍建議表；AVIF 編碼器傾向 libavif（可編可解），改用品質二分搜尋；兩格式統一自己算 PSNR。新增 M1.5。
- 2026-11-26 17:3x [Claude Code] AVIF 改參考 `convert_to_webp.sh`：預設固定參數（PNG q80 s3 yuv444、JPG q75 s4），品質搜尋降為選用；每張 AVIF 的執行緒要配合並行數壓低。WebP 維持 cpwebp 試轉。新增輸出位置與單檔模式兩項待確認。
- 2026-11-26 17:3x [使用者] 輸出格式預設 WebP 與 AVIF 都產生，可取消其一；支援單一檔案模式（輸出到原圖資料夾）。[Claude Code] 輸出位置建議預設與原圖同層、分格式資料夾為選項，待確認。
- 2026-11-26 17:3x [使用者] 輸出位置照建議（預設同層，分格式資料夾為選項）；輸出格式改為預設只勾 WebP，AVIF 預設不勾。
- 2026-11-26 17:42 [Claude Code] 畫出可點擊原型（設定、轉檔中、報告三個畫面），連結見「外部參考文獻」。數字皆為範例資料；撞名處理方式為暫定。
- 2026-11-26 17:43 [Claude Code] 使用者要換裝置，新增「目前進度（交接用）」段落：已定案事項、原型連結、下一步。
- 2026-11-27 09:03 [Claude Code] 使用者指示開始實作，專案放 `~/Documents/myCode/cpwebp-desktop`。完成 M0：Tauri 2 + Vue 3 + TS + Pinia 鷹架，libwebp 參數全數設得到，與 cwebp 比對 PNG 體積逐 byte 相同，見「M0 實測結果」。
- 2026-11-27 09:33 [Claude Code] 使用者指示「畫面照 artifact 原型做」。完成 WebP 的挑選邏輯、掃描與撞名、工作池與取消、三個畫面；AVIF 開關先停用。與規劃的差異見「實作與規劃的差異」。真 App 內的點擊流程尚未實測。
- 2026-11-27 09:39 [Claude Code] 原型新增深色模式，App 跟進：CSS 變數改用原型的 token 名稱與色值（淺色一併改成新的藍色系），標題列右側加淺色／深色切換，選擇存在 localStorage，沒選過時跟隨系統（原型畫布預設是 light，App 改成跟隨系統）。已在瀏覽器假後端檢查深淺兩色三個畫面，主控台無錯誤。
- 2026-11-27 [Claude Code] 套件管理改用 pnpm（`cb231c1`）。本文件從 Obsidian Vault 搬進專案 `docs/architecture.md`，之後只在專案內更新。
- 2026-11-27 10:13 [Claude Code] 完成 M1.5 固定參數：`libavif-sys`（aom）接上，PNG 與 avifenc 逐 byte 相同、JPG 差約 1%，見「M1.5 實測結果」。工作流程支援同時輸出 WebP 與 AVIF，設定頁 AVIF 開關啟用，進度與報告頁分格式顯示。品質搜尋未做。
- 2026-11-27 10:26 [Claude Code] 原型補上雙格式畫面（2b 轉檔中、3b 報告），與 App 的分格式總計、「較小」標記、資料夾列備註一致；設定頁兩種格式都開時「開始轉檔」連到雙格式畫面。
- 2026-11-27 10:36 [Claude Code] 完成 M4：後端 `preflight` 與「開始前確認」對話框（覆寫清單、撞名、原地刪原圖需再勾確認），順手修掉「目標在來源裡面被擋下時仍留下空資料夾」。Rust 測試 42 項。原型新增 1b、1c 兩張畫板，設定頁的「開始轉檔」改成先開對話框。
- 2026-11-27 10:52 [Claude Code] 完成 AVIF 品質搜尋：進階設定「AVIF 策略」可選品質搜尋與品質範圍（預設 50 到 95），每 5 一級二分找 PSNR ≥ 40 的最小檔，實測每張 3 到 4 次編碼、10 張中 9 張比固定參數小，見「AVIF 品質搜尋實測」。Rust 測試 50 項。原型設定頁的 AVIF 策略改為可選，新增 1d 畫板。
- 2026-11-27 11:25 [Claude Code] 設定頁新增「清除」來源與單一檔案模式的逐張移除；掃描結果的 `ScanEntry` 多帶 `absPath`。
- 2026-11-27 [使用者] 回報選圖片會被強制切到單一檔案模式，輸出沒進目標資料夾。[Claude Code] 圖片來源也可用「複製到目標」（只寫轉出的檔，不複製原圖）；「輸出位置」改名「輸出結構」。
- 2026-11-27 12:04 [Claude Code] 報告頁表頭可點擊排序（升冪 → 降冪 → 回預設路徑順序），沒有值的列固定排最後；依資料夾檢視時資料夾維持名稱順序，只排各層檔案。
- 2026-11-27 [使用者] 回報複製到目標時，開始前確認的「輸出到」不是自己設定的目標資料夾。[Claude Code] 換來源時不再把目標蓋成「來源-optimized」：只有目標空白或仍是上次自動帶入的值才更新；改選圖片或清除來源時，清掉前一個資料夾自動帶入的目標。
- 2026-11-27 [使用者] 回報資料夾只有 8 張要轉，進度卻顯示 0/12（其中 4 張已轉過），要求「已轉過就跳過」，並且按「再轉一批」時清除設定頁的圖檔。[Claude Code] 新增「跳過已轉過的圖」（進階設定，預設開，規則見「實作與規劃的差異」），原圖旁的既有輸出不再算撞名；設定頁清單與狀態列標出已轉過的張數，預檢、進度、報告列出跳過張數。「再轉一批」改成清除來源。Rust 測試 62 項。
- 2026-11-27 [使用者] 問每個模式都能選圖片了，「單一檔案」頁籤還要不要。[Claude Code] 併入「原地處理」：處理模式只剩複製到目標、原地處理兩個；原地處理圖片時輸出到各自原圖旁，可勾刪除原圖（預檢一樣要二次確認），分格式資料夾停用。後端移除 `Mode::Files`。Rust 測試 63 項。
- 2026-11-27 15:41 [Claude Code] 進行 M5：`pnpm build:mac` 產出 Universal（Intel＋Apple Silicon）.dmg，ad-hoc 簽章，只依賴系統框架；鎖定最低系統版本 10.15（原本 libaom 跟著 SDK 變成 26.1）。另一台 Mac 的驗收未做，見「M5 打包結果」。沒有新畫面，原型不需更新。
- 2026-11-27 [Claude Code] 整理 npm scripts：`pnpm dev` 開 App、`pnpm build` 打 Universal .dmg、`pnpm build:local` 只打本機架構；原前端指令改名 `dev:web`／`build:web`（tauri.conf.json 的 before 指令同步改）。打包完由 `scripts/collect-bundle.mjs` 把 .dmg 與 .app 複製到專案根目錄 `release/`（已加入 .gitignore）。
- 2026-11-30 [使用者] 要 WebP 改成「找 Tier 40 裡面體積最小的」。[Claude Code] `select.rs` 拿掉早停，每組試轉都跑完再挑。規則見「實作與規劃的差異」。Rust 測試 76 項（改寫 2 項早停測試）。
- 2026-11-30 [使用者] 問畫面與原圖一致比體積重要時該怎麼調，選了「保留 ICC」與「PNG 優先無損」。[Claude Code] 兩項都做，見「實作與規劃的差異」；局部失真指標（分塊最差 PSNR 或 SSIMULACRA2）未做。Rust 測試 82 項。
- 2026-11-30 [使用者] 回報用 `pnpm dev` 轉 JPG，報告仍有低於 40 dB，要求最少一定 ≥ 40 dB。[Claude Code] 用帶雜訊的 JPG 跑新版流程沒重現（WebP 41.1、AVIF 42.2 dB），使用者的圖未取得。改了兩處：PSNR 不透明圖只算 RGB（原本虛高約 1.25 dB）；拿掉「照樣輸出」選項，下限一律生效，後端未傳時預設改用無損。新增回歸測試「JPG 寫出的檔案都 ≥ 40 dB」。Rust 測試 83 項。
- 2026-11-30 [使用者] 回報 JPG 的 WebP 選到 q95（56.6 dB）且體積變大，想知道 q90 多少；接著提議在報告列出每組試轉的畫質。[Claude Code] 用 6 張 JPG 跑 probe 都選到 lossy_80，沒重現。新增報告的試轉明細（見「實作與規劃的差異」），用瀏覽器假後端點過，主控台無錯誤。Rust 測試 84 項。
- 2026-11-30 [使用者] 問報告總計在輸出比原始大時長條要不要調；接著問怎麼再壓小又一定 ≥ 40 dB。[Claude Code] 總計長條改以原始與輸出中較大者為全長，變大時用警告色、標題改「增加」（設計畫布同步）。WebP 有損改 q50～q100 整數二分、AVIF 搜尋改每 1 一級，見「細搜尋實測」：JPG 的 WebP 小 30%～34%，AVIF 3 張 PNG 沒變小、耗時增加。Rust 測試 83 項、clippy 0 警告。
- 2026-11-30 [使用者] 反映大量轉檔太慢，要兼顧品質與速度，沒有樣本圖要我自己想辦法測。[Claude Code] 用 Kodak 測試集、系統圖、Chrome 截圖組 37 張實測，見「速度實測」：慢在 JPG 的近無損與 PNG 無損 `-z 9`，不在品質搜尋。使用者選「照這個方向改，無損等級做成可選設定」：JPG 不再試近無損；新增「WebP 無損壓縮」設定，預設平衡 `-z 6`、可選最小體積 `-z 9`。整批 WebP 預估耗時降到約 16%，體積約 +5%（一般圖 +1%～2%）。設定頁的「WebP 試轉順序」說明同步改成現行流程。Rust 測試 84 項（新增 1 項）、clippy 0 警告、vue-tsc 通過。
- 2026-11-30 [使用者] 問怎麼避免體積變大又守住 40 dB、試轉演算法還能怎麼優化，提供 `footer_bg.jpg`（WebP 變大 75%）。[Claude Code] 查出是 4:2:0 讓 WebP 有損到不了 40 dB、直接跳無損；使用者依建議執行：未達標時先在近無損等級上二分再用無損，該圖改為原圖的 93.9%、42.64 dB（見「實作與規劃的差異」）。新增 `probe_options`。AVIF 量化級去重、內插搜尋等其他建議尚未做。Rust 測試 86 項、clippy 0 警告。

---

## 參考資源

### 相關規劃
- 同類規劃（Obsidian Vault）：`專案架構/升級評估工具-架構規劃.md`

### 外部參考文獻
- [UI 原型（Claude 設計畫布，僅自己可見）](https://claude.ai/artifact/ARSSx768jptCXx5vj9pcC3)
- [libwebp-sys（crates.io）](https://crates.io/crates/libwebp-sys)
- [libwebp 進階編碼 API](https://developers.google.com/speed/webp/docs/api)
- [libavif（GitHub）](https://github.com/AOMediaCodec/libavif)
- [ravif（crates.io）](https://crates.io/crates/ravif)
- [Tauri 2：Calling the Frontend from Rust（Channel）](https://v2.tauri.app/develop/calling-frontend/)
- [cwebp 參數說明](https://developers.google.com/speed/webp/docs/cwebp)
- 2026-11-27 [Claude Code] 使用者要求設計 logo 並取名。App 改名 Pixsift，圖示原稿 `src-tauri/icons/app-icon.svg`（大框篩成小圖＋綠勾，藍色沿用 UI accent），以 `tauri icon` 產出各尺寸。`productName`、視窗與網頁標題已改；identifier 維持 `com.local.cpwebp-desktop`。
