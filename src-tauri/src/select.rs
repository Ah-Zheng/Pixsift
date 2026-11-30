//! 挑選規則（WebP、AVIF 共用），照 cpwebp.sh：
//! 1. 只考慮比原圖小的結果，取 Tier 最高者；同 Tier 取最小。
//!    因此有 Tier 40 時，挑的是 Tier 40 裡體積最小的那份。
//! 2. 全部都不比原圖小時，以體積最小的那份當保底。
//!
//! 與 cpwebp.sh 不同：腳本拿到 Tier 40 就早停，這裡每組參數都試完，
//! 才不會停在順序較前、但體積較大的 Tier 40 結果。
//!
//! 多段試轉（例如 WebP 的無損、有損品質搜尋、近無損）共用同一個 `Picker`，最後一起挑。
//!
//! 開啟「畫質下限」（`floor`）時，未達 Tier 40 的結果不參與 1、2；
//! 全部都未達標就回傳 `BelowFloor`，交給呼叫端決定保留原圖或改用無損。

use crate::metrics::{Psnr, tier};

/// 一次試轉的結果。
#[derive(Debug, Clone)]
pub struct Candidate {
    pub trial: String,
    pub data: Vec<u8>,
    pub psnr: Psnr,
    pub tier: u8,
}

impl Candidate {
    pub fn new(trial: impl Into<String>, data: Vec<u8>, psnr: Psnr) -> Self {
        Candidate {
            trial: trial.into(),
            data,
            psnr,
            tier: tier(psnr),
        }
    }
}

#[derive(Debug)]
pub enum Selection {
    /// 找到比原圖小的結果。
    Smaller(Candidate),
    /// 全部都不比原圖小，這是體積最小的保底結果。
    Larger(Candidate),
    /// 開了畫質下限，但沒有任何結果達到 Tier 40；附上 PSNR 最高的那份供報告。
    BelowFloor(Candidate),
    /// 每組參數都失敗，附上最後一個錯誤。
    Failed(String),
    Canceled,
}

/// 規則 1、2 的累積器：收下每個結果，最後挑出比原圖小且 Tier 最高（同 Tier 取最小）者，
/// 沒有比原圖小的就取體積最小的保底。
pub struct Picker {
    orig_bytes: u64,
    floor: bool,
    best: Option<Candidate>,
    fallback: Option<Candidate>,
    /// 開了畫質下限時，被擋下的結果中 PSNR 最高者。
    rejected: Option<Candidate>,
    last_error: String,
}

fn psnr_value(p: Psnr) -> f64 {
    match p {
        Psnr::Db(v) => v,
        Psnr::Inf => f64::INFINITY,
    }
}

impl Picker {
    pub fn new(orig_bytes: u64, floor: bool) -> Self {
        Picker {
            orig_bytes,
            floor,
            best: None,
            fallback: None,
            rejected: None,
            last_error: String::from("沒有可用的試轉參數"),
        }
    }

    /// 收下一次試轉的結果；`Err` 只記下錯誤訊息，全部失敗時回報最後一個。
    pub fn take(&mut self, r: Result<Candidate, String>) {
        match r {
            Ok(c) => self.offer(c),
            Err(e) => self.last_error = e,
        }
    }

    pub fn offer(&mut self, cand: Candidate) {
        let size = cand.data.len();
        if self.floor && cand.tier < 40 {
            if self
                .rejected
                .as_ref()
                .is_none_or(|r| psnr_value(cand.psnr) > psnr_value(r.psnr))
            {
                self.rejected = Some(cand);
            }
            return;
        }
        if (size as u64) < self.orig_bytes {
            let better = self
                .best
                .as_ref()
                .is_none_or(|b| cand.tier > b.tier || (cand.tier == b.tier && size < b.data.len()));
            if better {
                self.best = Some(cand);
            }
        } else if self.fallback.as_ref().is_none_or(|f| size < f.data.len()) {
            self.fallback = Some(cand);
        }
    }

    /// 是否已有比原圖小、且（開了畫質下限時）到 Tier 40 的結果，也就是 `finish` 會回傳 `Smaller`。
    pub fn has_smaller(&self) -> bool {
        self.best.is_some()
    }

    pub fn finish(self) -> Selection {
        match (self.best, self.fallback, self.rejected) {
            (Some(b), _, _) => Selection::Smaller(b),
            (None, Some(f), _) => Selection::Larger(f),
            (None, None, Some(r)) => Selection::BelowFloor(r),
            (None, None, None) => Selection::Failed(self.last_error),
        }
    }
}

/// 逐一跑完所有試轉再挑選（不早停）。`floor` 為畫質下限（Tier 40），`run` 回傳 `None` 代表已取消。
pub fn select<I, F>(orig_bytes: u64, floor: bool, trials: I, mut run: F) -> Selection
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Option<Result<Candidate, String>>,
{
    let mut picker = Picker::new(orig_bytes, floor);
    for trial in trials {
        match run(trial) {
            None => return Selection::Canceled,
            Some(r) => picker.take(r),
        }
    }
    picker.finish()
}

/// 二分搜尋最多要跑幾次（`levels` 有 n 級時為 ⌊log2 n⌋ + 1）。
pub fn bisect_steps(n: usize) -> usize {
    if n == 0 { 0 } else { n.ilog2() as usize + 1 }
}

/// 品質二分搜尋：`levels` 由低到高排列，找出 Tier 40 的最低一級。
/// 畫質大致隨品質上升，所以達標就往低找、未達標（或編碼失敗）就往高找。
/// 試過的結果照規則 1、2 挑選，因此找不到 Tier 40 時仍取 Tier 最高的那份。
/// `run` 收到品質與第幾次（從 1 起算），回傳 `None` 代表已取消。
pub fn bisect<T: Copy, F>(orig_bytes: u64, floor: bool, levels: &[T], run: F) -> Selection
where
    F: FnMut(T, usize) -> Option<Result<Candidate, String>>,
{
    let mut picker = Picker::new(orig_bytes, floor);
    if bisect_into(&mut picker, levels, run).is_none() {
        return Selection::Canceled;
    }
    picker.finish()
}

/// 同 `bisect`，但結果交給呼叫端的 `picker`，可與其他試轉一起挑選。取消時回傳 `None`。
pub fn bisect_into<T: Copy, F>(picker: &mut Picker, levels: &[T], mut run: F) -> Option<()>
where
    F: FnMut(T, usize) -> Option<Result<Candidate, String>>,
{
    let (mut lo, mut hi) = (0usize, levels.len());
    let mut step = 0;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        step += 1;
        let r = run(levels[mid], step)?;
        let good = matches!(&r, Ok(c) if c.tier == 40);
        picker.take(r);
        if good {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 測試用：(名稱, 體積, PSNR)
    fn fake(list: &[(&str, usize, f64)]) -> Vec<Candidate> {
        list.iter()
            .map(|&(n, size, p)| {
                let psnr = if p.is_infinite() {
                    Psnr::Inf
                } else {
                    Psnr::Db(p)
                };
                Candidate::new(n, vec![0; size], psnr)
            })
            .collect()
    }

    fn run_all(orig: u64, cands: Vec<Candidate>) -> (Selection, Vec<String>) {
        let mut tried = Vec::new();
        let sel = select(orig, false, cands, |c| {
            tried.push(c.trial.clone());
            Some(Ok(c))
        });
        (sel, tried)
    }

    fn name(sel: &Selection) -> &str {
        match sel {
            Selection::Smaller(c) | Selection::Larger(c) | Selection::BelowFloor(c) => &c.trial,
            _ => "",
        }
    }

    #[test]
    fn picks_smallest_tier_40_after_trying_all() {
        let (sel, tried) = run_all(
            1000,
            fake(&[
                ("a", 900, 38.0),
                ("b", 950, 41.0),
                ("c", 100, 45.0),
                ("d", 50, 39.0),
            ]),
        );
        assert!(matches!(sel, Selection::Smaller(_)));
        assert_eq!(name(&sel), "c", "Tier 40 裡最小的，不是第一個到 40 的 b");
        assert_eq!(tried, ["a", "b", "c", "d"], "拿到 Tier 40 後仍試完");
    }

    #[test]
    fn higher_tier_beats_smaller_size() {
        let (sel, _) = run_all(1000, fake(&[("a", 300, 31.0), ("b", 800, 36.0)]));
        assert_eq!(name(&sel), "b");
    }

    #[test]
    fn same_tier_prefers_smaller() {
        let (sel, _) = run_all(
            1000,
            fake(&[("a", 800, 36.0), ("b", 500, 38.0), ("c", 600, 35.5)]),
        );
        assert_eq!(name(&sel), "b");
    }

    #[test]
    fn tier_0_still_selected_if_smaller() {
        let (sel, _) = run_all(1000, fake(&[("a", 500, 20.0)]));
        assert!(matches!(sel, Selection::Smaller(_)));
    }

    #[test]
    fn equal_size_counts_as_not_smaller() {
        let (sel, _) = run_all(1000, fake(&[("a", 1000, f64::INFINITY), ("b", 1200, 41.0)]));
        assert!(matches!(sel, Selection::Larger(_)));
        assert_eq!(name(&sel), "a", "保底取體積最小者");
    }

    #[test]
    fn failures_are_skipped_and_reported() {
        let sel = select(1000, false, ["x", "y"], |n| Some(Err(format!("{n} 壞了"))));
        assert!(matches!(sel, Selection::Failed(ref e) if e == "y 壞了"));

        let mut first = true;
        let sel = select(1000, false, ["x", "y"], |n| {
            if std::mem::take(&mut first) {
                Some(Err("壞".into()))
            } else {
                Some(Ok(Candidate::new(n, vec![0; 10], Psnr::Db(41.0))))
            }
        });
        assert_eq!(name(&sel), "y");
    }

    #[test]
    fn cancel_stops_immediately() {
        let mut calls = 0;
        let sel = select(1000, false, ["x", "y"], |_| {
            calls += 1;
            None
        });
        assert!(matches!(sel, Selection::Canceled));
        assert_eq!(calls, 1);
    }

    /// 假的品質曲線：品質 q 的體積為 q×10，PSNR 為 q/2。
    fn curve(q: i32) -> Candidate {
        Candidate::new(
            format!("q{q}"),
            vec![0; q as usize * 10],
            Psnr::Db(q as f64 / 2.0),
        )
    }

    #[test]
    fn bisect_finds_lowest_tier_40_level() {
        let levels: Vec<i32> = (50..=100).step_by(5).collect(); // 11 級
        let mut tried = Vec::new();
        let sel = bisect(10_000, false, &levels, |q, step| {
            tried.push((q, step));
            Some(Ok(curve(q)))
        });
        assert_eq!(name(&sel), "q80", "PSNR 40 的最低品質");
        assert!(tried.len() <= bisect_steps(levels.len()), "{tried:?}");
        assert_eq!(
            tried.iter().map(|t| t.1).collect::<Vec<_>>(),
            (1..=tried.len()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn bisect_without_tier_40_keeps_best_tier() {
        let levels = [50, 60, 70]; // PSNR 25、30、35，到不了 40
        let sel = bisect(10_000, false, &levels, |q, _| Some(Ok(curve(q))));
        assert!(matches!(sel, Selection::Smaller(_)));
        assert_eq!(name(&sel), "q70");
    }

    #[test]
    fn bisect_larger_than_original_falls_back_to_smallest() {
        let sel = bisect(100, false, &[80, 90, 100], |q, _| Some(Ok(curve(q))));
        assert!(matches!(sel, Selection::Larger(_)));
        assert_eq!(name(&sel), "q80");
    }

    #[test]
    fn bisect_treats_error_as_not_good_enough() {
        let sel = bisect(10_000, false, &[60, 80, 90], |q, _| {
            if q == 80 {
                Some(Err("壞".into()))
            } else {
                Some(Ok(curve(q)))
            }
        });
        assert_eq!(name(&sel), "q90");
        let sel = bisect(10_000, false, &[80], |_, _| Some(Err("壞".into())));
        assert!(matches!(sel, Selection::Failed(ref e) if e == "壞"));
    }

    #[test]
    fn bisect_cancel_and_steps() {
        assert!(matches!(
            bisect(10, false, &[1, 2], |_: i32, _| None),
            Selection::Canceled
        ));
        assert_eq!(bisect_steps(0), 0);
        assert_eq!(bisect_steps(1), 1);
        assert_eq!(bisect_steps(9), 4);
        assert_eq!(bisect_steps(11), 4);
    }

    #[test]
    fn bisect_into_shares_picker_with_other_trials() {
        // 先收一份 Tier 40、體積 500 的結果，搜尋找到的 q80（800 B）不比它小，最後仍選先前那份
        let mut picker = Picker::new(10_000, true);
        picker.offer(Candidate::new("near", vec![0; 500], Psnr::Db(45.0)));
        bisect_into(&mut picker, &[50, 60, 70, 80, 90], |q, _| {
            Some(Ok(curve(q)))
        })
        .unwrap();
        assert_eq!(name(&picker.finish()), "near");

        // has_smaller：未達標或比原圖大的結果都不算
        let mut picker = Picker::new(1000, true);
        picker.offer(Candidate::new("low", vec![0; 100], Psnr::Db(37.0)));
        picker.offer(Candidate::new("big", vec![0; 2000], Psnr::Db(45.0)));
        assert!(!picker.has_smaller());
        picker.offer(Candidate::new("ok", vec![0; 900], Psnr::Db(42.0)));
        assert!(picker.has_smaller());

        let mut picker = Picker::new(10_000, true);
        assert!(bisect_into(&mut picker, &[1, 2], |_: i32, _| None).is_none());
    }

    fn run_floor(orig: u64, cands: Vec<Candidate>) -> Selection {
        select(orig, true, cands, |c| Some(Ok(c)))
    }

    #[test]
    fn floor_skips_smaller_results_below_tier_40() {
        // 沒有下限時會選 b（Tier 35、比原圖小）；有下限時只剩比原圖大的 c 可選
        let sel = run_floor(
            1000,
            fake(&[("a", 300, 31.0), ("b", 800, 36.0), ("c", 1200, 42.0)]),
        );
        assert!(matches!(sel, Selection::Larger(_)));
        assert_eq!(name(&sel), "c");
    }

    #[test]
    fn floor_picks_smallest_tier_40() {
        let mut tried = Vec::new();
        let sel = select(
            1000,
            true,
            fake(&[("a", 500, 38.0), ("b", 900, 40.5), ("c", 100, 45.0)]),
            |c| {
                tried.push(c.trial.clone());
                Some(Ok(c))
            },
        );
        assert!(matches!(sel, Selection::Smaller(_)));
        assert_eq!(name(&sel), "c");
        assert_eq!(tried, ["a", "b", "c"]);
    }

    #[test]
    fn floor_with_nothing_good_reports_highest_psnr() {
        let sel = run_floor(
            1000,
            fake(&[("a", 300, 31.0), ("b", 1500, 39.9), ("c", 800, 36.0)]),
        );
        assert!(matches!(sel, Selection::BelowFloor(_)));
        assert_eq!(name(&sel), "b", "附上 PSNR 最高的那份");
    }

    #[test]
    fn floor_failures_still_fail() {
        let sel = select(1000, true, ["x"], |_| Some(Err("壞".into())));
        assert!(matches!(sel, Selection::Failed(_)));
    }

    #[test]
    fn bisect_with_floor_never_returns_below_40() {
        // curve：PSNR = q/2，q80 起才到 40
        let sel = bisect(10_000, true, &[50, 60, 70, 80, 90], |q, _| {
            Some(Ok(curve(q)))
        });
        assert_eq!(name(&sel), "q80");
        let sel = bisect(10_000, true, &[50, 60, 70], |q, _| Some(Ok(curve(q))));
        assert!(matches!(sel, Selection::BelowFloor(_)));
        assert_eq!(name(&sel), "q70");
    }
}
