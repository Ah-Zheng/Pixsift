# Pixsift

批次把圖片轉成 WebP／AVIF：每張圖以多組參數試轉，在畫質門檻內挑出最小的檔案。專案資料夾與 crate 仍沿用舊名 `cpwebp-desktop`。

把 `cpwebp.sh`（批次複製圖片，以多組參數試轉並挑最佳 WebP）做成 Tauri 2 + Vue 3 + TypeScript 桌面應用，另可輸出 AVIF（預設參數同 `convert_to_webp.sh`，進階設定可改成品質搜尋）。
架構規劃、進度與待確認事項見 [`docs/architecture.md`](docs/architecture.md)。

## 開發

```bash
pnpm install
pnpm dev                    # 開 App
pnpm dev:web                # 只開前端；用一般瀏覽器開 http://localhost:1420 會載入假後端（src/dev/mockBackend.ts）
pnpm typecheck              # 前端型別檢查
cd src-tauri && cargo test  # Rust 單元與整合測試
```

## 與 cwebp 比對

```bash
cd src-tauri
cargo run --release --example probe -- 圖1.png 圖2.jpg   # 每組試轉參數並排列出 Rust 版與 cwebp 的體積、PSNR、耗時
cargo run --release --example probe_avif -- 圖1.png 圖2.jpg   # AVIF 固定參數與 avifenc 比對
cargo run --release --example probe_avif_search -- 圖1.png 圖2.jpg   # AVIF 固定參數與品質搜尋並排比較
```

建置需要 cmake 與 nasm（`brew install cmake nasm`），用來編譯內建的 libavif／libaom；首次編譯約 2 到 3 分鐘。

## 打包（macOS）

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin   # 第一次需要
pnpm build       # Universal（Intel＋Apple Silicon），約 10 分鐘
```

打包完會把 `Pixsift_<版本>_universal.dmg` 與 `Pixsift.app` 複製到專案根目錄的 `release/`（`scripts/collect-bundle.mjs`，已加入 .gitignore）；原始產出仍在 `src-tauri/target/universal-apple-darwin/release/bundle/`。只要本機架構可用 `pnpm build:local`（較快，一樣複製到 `release/`）。

- libwebp、libavif、libaom 都靜態連結，使用者的 Mac 不需安裝任何套件；最低系統版本 macOS 10.15（Apple Silicon 為 11.0）。
- 最低版本由 `src-tauri/.cargo/config.toml` 的 `MACOSX_DEPLOYMENT_TARGET` 與 `tauri.conf.json` 的 `bundle.macOS.minimumSystemVersion` 共同決定，要改時兩處一起改。
- 只有 ad-hoc 簽章、沒有公證：從網路或 AirDrop 拿到的 App，第一次要在 Finder 按右鍵 →「打開」，或到「系統設定 → 隱私權與安全性」按「強制打開」。若顯示「已損毀」，執行 `xattr -cr /Applications/Pixsift.app`。

## 圖示

原稿是 `src-tauri/icons/app-icon.svg`，改完執行 `pnpm tauri icon src-tauri/icons/app-icon.svg` 重產各尺寸，再刪掉多產出的 `android/`、`ios/`、`64x64.png`。

## 結構

| 路徑 | 內容 |
|---|---|
| `src-tauri/src/source.rs` | 原圖解碼（每張只解碼一次） |
| `src-tauri/src/encoders/webp.rs` | libwebp 編碼、試轉清單 |
| `src-tauri/src/encoders/avif.rs` | libavif（aom）編碼與解碼、固定參數與品質搜尋範圍、JPG 色彩取樣判斷 |
| `src-tauri/src/metrics.rs` | PSNR、Tier |
| `src-tauri/src/select.rs` | 挑選與保底規則、AVIF 品質二分搜尋 |
| `src-tauri/src/scanner.rs` | 掃描、分類、撞名處理 |
| `src-tauri/src/job.rs` | 複製、工作池、取消、原子寫入、進度事件 |
| `src-tauri/src/commands.rs` | Tauri commands |
| `src/views/` | 設定、轉檔中、報告三個畫面 |
| `src/components/PreflightDialog.vue` | 開始前確認（預檢）對話框 |
| `src/stores/job.ts` | Pinia store |
