//! 掃描：找出圖檔、分類為「轉檔」或「只複製」，並預先決定輸出檔名（含撞名處理）。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

/// 會被掃到（複製模式會帶過去）的副檔名，同 cpwebp.sh。
pub const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "ico", "webp", "bmp", "tiff", "heic", "avif",
];
/// 第一版會轉檔的副檔名（與腳本相同）。
pub const CONVERT_EXTS: &[&str] = &["png", "jpg", "jpeg"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Convert,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    Folder,
    Files,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// 相對路徑（`/` 分隔）。來源是圖片時相對於共同上層資料夾。
    pub rel_path: String,
    /// 絕對路徑：來源是圖片時，前端用它從來源清單移除單張圖。
    pub abs_path: PathBuf,
    /// 小寫副檔名。
    pub ext: String,
    pub size: u64,
    pub action: Action,
    /// 輸出與別的檔案撞名，已改用 `原檔名.原副檔名.webp`。
    pub clash: bool,
    /// 輸出的相對路徑，不含輸出副檔名（僅轉檔項目），例如 `img/a` 或撞名時的 `img/a.png`。
    /// 各格式在後面加 `.webp`、`.avif`，兩種格式的檔名因此永遠成對。
    pub output_base: Option<String>,
    /// 原圖旁已有的同名輸出（`webp`、`avif`），代表這張圖轉過了；僅轉檔項目。
    pub existing_outputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub kind: SourceKind,
    /// 來源是資料夾時為該資料夾；來源是圖片時為 None。
    pub root: Option<String>,
    pub entries: Vec<Entry>,
    pub total: usize,
    pub convertible: usize,
    pub copy_only: usize,
    pub bytes: u64,
    /// 撞名的輸出（不含副檔名），例如 `icons/close`。
    pub clash_groups: Vec<String>,
}

fn ext_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

fn is_hidden(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| n.starts_with('.'))
}

/// 依輸入判斷：一個資料夾 → 資料夾模式；否則視為檔案清單。
pub fn scan(paths: &[PathBuf]) -> Result<ScanResult, String> {
    match paths {
        [] => Err("沒有選擇任何來源".into()),
        [one] if one.is_dir() => scan_folder(one),
        many => {
            if let Some(d) = many.iter().find(|p| p.is_dir()) {
                return Err(format!("一次只能選一個資料夾，或多張圖片：{}", d.display()));
            }
            scan_files(many)
        }
    }
}

pub fn scan_folder(root: &Path) -> Result<ScanResult, String> {
    if !root.is_dir() {
        return Err(format!("不是資料夾：{}", root.display()));
    }
    let mut entries = Vec::new();
    let walker = walkdir::WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_hidden(e.file_name()));
    for item in walker {
        let item = item.map_err(|e| format!("讀取資料夾失敗：{e}"))?;
        if !item.file_type().is_file() {
            continue;
        }
        let Some(ext) = ext_of(item.path()) else {
            continue;
        };
        if !IMAGE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let rel_path = slash_path(item.path().strip_prefix(root).unwrap_or(item.path()));
        let size = item.metadata().map(|m| m.len()).unwrap_or(0);
        entries.push(new_entry(rel_path, item.path().to_path_buf(), ext, size));
    }
    Ok(finish(
        SourceKind::Folder,
        Some(root.to_string_lossy().into()),
        entries,
    ))
}

pub fn scan_files(paths: &[PathBuf]) -> Result<ScanResult, String> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for p in paths {
        let meta = std::fs::metadata(p).map_err(|e| format!("無法讀取 {}：{e}", p.display()))?;
        let Some(ext) = ext_of(p).filter(|e| CONVERT_EXTS.contains(&e.as_str())) else {
            continue;
        };
        if !seen.insert(p.clone()) {
            continue;
        }
        entries.push(new_entry(String::new(), p.clone(), ext, meta.len()));
    }
    if entries.is_empty() {
        return Err("沒有可轉檔的圖片（目前支援 PNG、JPG）".into());
    }
    // 相對於所有圖片共同的上層資料夾：同一資料夾時就是檔名，
    // 不同資料夾的同名圖（a/logo.png、b/logo.png）才不會在報告與進度裡變成同一筆
    let base = common_parent(entries.iter().map(|e| e.abs_path.as_path()));
    for e in &mut entries {
        e.rel_path = slash_path(e.abs_path.strip_prefix(&base).unwrap_or(&e.abs_path));
    }
    Ok(finish(SourceKind::Files, None, entries))
}

fn common_parent<'a>(mut paths: impl Iterator<Item = &'a Path>) -> PathBuf {
    let Some(first) = paths.next() else {
        return PathBuf::new();
    };
    let mut base = first.parent().unwrap_or(first).to_path_buf();
    for p in paths {
        while !p.starts_with(&base) && base.pop() {}
    }
    base
}

/// 相對路徑轉成 `/` 分隔的字串。
fn slash_path(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn new_entry(rel_path: String, abs_path: PathBuf, ext: String, size: u64) -> Entry {
    let action = if CONVERT_EXTS.contains(&ext.as_str()) {
        Action::Convert
    } else {
        Action::Copy
    };
    Entry {
        rel_path,
        abs_path,
        ext,
        size,
        action,
        clash: false,
        output_base: None,
        existing_outputs: Vec::new(),
    }
}

/// 輸出格式的副檔名；原圖旁已有同名的這些檔案時，視為已轉過。
const OUTPUT_EXTS: &[&str] = &["webp", "avif"];

/// 決定輸出檔名。同一資料夾內「去掉副檔名後同名」的轉檔項目，
/// 第一個用 `name`，其餘改用 `name.原副檔名`（之後再加輸出副檔名）。
/// 原圖旁已有的同名 .webp／.avif 不算撞名：那是這張圖之前的輸出，記在 `existing_outputs`。
fn finish(kind: SourceKind, root: Option<String>, mut entries: Vec<Entry>) -> ScanResult {
    // key：(輸出所在資料夾, 去副檔名後的檔名)；來源是圖片時以實際父資料夾區分。
    let key_of = |e: &Entry| -> (String, String) {
        let dir = match kind {
            SourceKind::Folder => e
                .rel_path
                .rsplit_once('/')
                .map(|(d, _)| d.to_string())
                .unwrap_or_default(),
            SourceKind::Files => e
                .abs_path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let file = e.rel_path.rsplit('/').next().unwrap_or(&e.rel_path);
        let stem = file
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(file)
            .to_lowercase();
        (dir, stem)
    };

    let mut groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        if e.action == Action::Convert {
            groups.entry(key_of(e)).or_default().push(i);
        }
    }

    let mut clash_groups = Vec::new();
    for idxs in groups.values() {
        let clash = idxs.len() > 1;
        if clash {
            let first = &entries[idxs[0]].rel_path;
            clash_groups.push(
                first
                    .rsplit_once('.')
                    .map(|(s, _)| s)
                    .unwrap_or(first)
                    .to_string(),
            );
        }
        for (n, &i) in idxs.iter().enumerate() {
            let e = &mut entries[i];
            e.clash = clash;
            let base = if n == 0 {
                e.rel_path
                    .rsplit_once('.')
                    .map(|(s, _)| s.to_string())
                    .unwrap_or(e.rel_path.clone())
            } else {
                e.rel_path.clone()
            };
            let name = base.rsplit('/').next().unwrap_or(&base);
            e.existing_outputs = OUTPUT_EXTS
                .iter()
                .filter(|x| e.abs_path.with_file_name(format!("{name}.{x}")).exists())
                .map(|x| x.to_string())
                .collect();
            e.output_base = Some(base);
        }
    }

    let convertible = entries
        .iter()
        .filter(|e| e.action == Action::Convert)
        .count();
    ScanResult {
        kind,
        root,
        total: entries.len(),
        convertible,
        copy_only: entries.len() - convertible,
        bytes: entries.iter().map(|e| e.size).sum(),
        clash_groups,
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cpwebp-scan-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    /// WebP 輸出的相對路徑。
    fn out(r: &ScanResult, rel: &str) -> Option<String> {
        r.entries
            .iter()
            .find(|e| e.rel_path == rel)
            .and_then(|e| e.output_base.as_ref())
            .map(|b| format!("{b}.webp"))
    }

    #[test]
    fn classifies_and_skips_hidden_and_unknown() {
        let d = tmpdir("classify");
        for f in [
            "a.png",
            "b.JPG",
            "sub/c.jpeg",
            "logo.svg",
            "notes.txt",
            ".hidden/x.png",
            ".DS_Store",
        ] {
            touch(&d, f);
        }
        let r = scan_folder(&d).unwrap();
        let rels: Vec<_> = r.entries.iter().map(|e| e.rel_path.as_str()).collect();
        assert_eq!(rels, ["a.png", "b.JPG", "logo.svg", "sub/c.jpeg"]);
        assert_eq!((r.convertible, r.copy_only), (3, 1));
        assert_eq!(out(&r, "sub/c.jpeg").as_deref(), Some("sub/c.webp"));
        assert_eq!(out(&r, "logo.svg"), None);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn same_stem_in_same_folder_clashes() {
        // 已知問題 2：icon.png 與 icon.jpg 都會輸出 icon.webp
        let d = tmpdir("clash");
        for f in ["icons/close.jpg", "icons/close.png", "other/close.png"] {
            touch(&d, f);
        }
        let r = scan_folder(&d).unwrap();
        assert_eq!(
            out(&r, "icons/close.jpg").as_deref(),
            Some("icons/close.webp")
        );
        assert_eq!(
            out(&r, "icons/close.png").as_deref(),
            Some("icons/close.png.webp")
        );
        assert_eq!(
            out(&r, "other/close.png").as_deref(),
            Some("other/close.webp"),
            "不同資料夾不算撞名"
        );
        assert_eq!(r.clash_groups, ["icons/close"]);
        let outs: HashSet<_> = r
            .entries
            .iter()
            .filter_map(|e| e.output_base.clone())
            .collect();
        assert_eq!(outs.len(), r.convertible, "輸出路徑不可重複");
        fs::remove_dir_all(d).unwrap();
    }

    fn existing(r: &ScanResult, rel: &str) -> Vec<String> {
        r.entries
            .iter()
            .find(|e| e.rel_path == rel)
            .map(|e| e.existing_outputs.clone())
            .unwrap_or_default()
    }

    #[test]
    fn existing_outputs_mark_converted_not_clash() {
        let d = tmpdir("existing");
        for f in ["a.png", "a.webp", "b.png", "b.avif", "b.webp", "c.jpg"] {
            touch(&d, f);
        }
        let r = scan_folder(&d).unwrap();
        assert_eq!(
            out(&r, "a.png").as_deref(),
            Some("a.webp"),
            "既有輸出不算撞名"
        );
        assert_eq!(existing(&r, "a.png"), ["webp"]);
        assert_eq!(existing(&r, "b.png"), ["webp", "avif"]);
        assert!(existing(&r, "c.jpg").is_empty());
        assert!(r.clash_groups.is_empty());
        fs::remove_dir_all(d).unwrap();

        let d = tmpdir("existing-files");
        touch(&d, "c.jpg");
        touch(&d, "c.avif");
        let r = scan(&[d.join("c.jpg")]).unwrap();
        assert_eq!(out(&r, "c.jpg").as_deref(), Some("c.webp"));
        assert_eq!(existing(&r, "c.jpg"), ["avif"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn existing_output_of_renamed_clash_uses_long_name() {
        // close.jpg 佔走 close.webp，close.png 的輸出是 close.png.webp
        let d = tmpdir("existing-clash");
        for f in ["close.jpg", "close.png", "close.png.webp"] {
            touch(&d, f);
        }
        let r = scan_folder(&d).unwrap();
        assert!(existing(&r, "close.jpg").is_empty());
        assert_eq!(existing(&r, "close.png"), ["webp"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn files_mode_same_name_in_different_folders_get_distinct_paths() {
        let d = tmpdir("files-dup");
        touch(&d, "a/logo.png");
        touch(&d, "b/logo.png");
        let r = scan(&[d.join("a/logo.png"), d.join("b/logo.png")]).unwrap();
        let rels: Vec<_> = r.entries.iter().map(|e| e.rel_path.as_str()).collect();
        assert_eq!(
            rels,
            ["a/logo.png", "b/logo.png"],
            "報告與進度以路徑區分每張圖"
        );
        assert!(r.clash_groups.is_empty(), "不同資料夾不算撞名");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn files_mode_only_takes_convertible() {
        let d = tmpdir("files");
        touch(&d, "x.png");
        touch(&d, "y.gif");
        let r = scan(&[d.join("x.png"), d.join("y.gif")]).unwrap();
        assert_eq!(r.kind, SourceKind::Files);
        assert_eq!(r.entries.len(), 1);
        assert_eq!(out(&r, "x.png").as_deref(), Some("x.webp"));
        assert!(scan(&[d.join("y.gif")]).is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
