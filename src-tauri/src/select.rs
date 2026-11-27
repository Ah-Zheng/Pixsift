//! 挑選規則（WebP、AVIF 共用），照 cpwebp.sh：
//! 1. 只考慮比原圖小的結果，取 Tier 最高者；同 Tier 取最小。
//! 2. 拿到 Tier 40 立即早停。
//! 3. 全部都不比原圖小時，以體積最小的那份當保底。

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
    /// 每組參數都失敗，附上最後一個錯誤。
    Failed(String),
    Canceled,
}

/// 規則 1、3 的累積器：收下每個結果，最後挑出比原圖小且 Tier 最高（同 Tier 取最小）者，
/// 沒有比原圖小的就取體積最小的保底。
struct Picker {
    orig_bytes: u64,
    best: Option<Candidate>,
    fallback: Option<Candidate>,
    last_error: String,
}

impl Picker {
    fn new(orig_bytes: u64) -> Self {
        Picker {
            orig_bytes,
            best: None,
            fallback: None,
            last_error: String::from("沒有可用的試轉參數"),
        }
    }

    fn offer(&mut self, cand: Candidate) {
        let size = cand.data.len();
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

    fn has_tier_40(&self) -> bool {
        self.best.as_ref().is_some_and(|b| b.tier == 40)
    }

    fn finish(self) -> Selection {
        match (self.best, self.fallback) {
            (Some(b), _) => Selection::Smaller(b),
            (None, Some(f)) => Selection::Larger(f),
            (None, None) => Selection::Failed(self.last_error),
        }
    }
}

/// 逐一跑試轉並挑選。`run` 回傳 `None` 代表已取消。
pub fn select<I, F>(orig_bytes: u64, trials: I, mut run: F) -> Selection
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Option<Result<Candidate, String>>,
{
    let mut picker = Picker::new(orig_bytes);
    for trial in trials {
        match run(trial) {
            None => return Selection::Canceled,
            Some(Err(e)) => picker.last_error = e,
            Some(Ok(c)) => {
                picker.offer(c);
                if picker.has_tier_40() {
                    break;
                }
            }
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
/// 試過的結果照規則 1、3 挑選、不早停，因此找不到 Tier 40 時仍取 Tier 最高的那份。
/// `run` 收到品質與第幾次（從 1 起算），回傳 `None` 代表已取消。
pub fn bisect<T: Copy, F>(orig_bytes: u64, levels: &[T], mut run: F) -> Selection
where
    F: FnMut(T, usize) -> Option<Result<Candidate, String>>,
{
    let mut picker = Picker::new(orig_bytes);
    let (mut lo, mut hi) = (0usize, levels.len());
    let mut step = 0;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        step += 1;
        let good = match run(levels[mid], step) {
            None => return Selection::Canceled,
            Some(Err(e)) => {
                picker.last_error = e;
                false
            }
            Some(Ok(c)) => {
                let good = c.tier == 40;
                picker.offer(c);
                good
            }
        };
        if good {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    picker.finish()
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
        let sel = select(orig, cands, |c| {
            tried.push(c.trial.clone());
            Some(Ok(c))
        });
        (sel, tried)
    }

    fn name(sel: &Selection) -> &str {
        match sel {
            Selection::Smaller(c) | Selection::Larger(c) => &c.trial,
            _ => "",
        }
    }

    #[test]
    fn early_exit_on_first_tier_40() {
        let (sel, tried) = run_all(
            1000,
            fake(&[("a", 900, 38.0), ("b", 950, 41.0), ("c", 100, 45.0)]),
        );
        assert!(matches!(sel, Selection::Smaller(_)));
        assert_eq!(name(&sel), "b");
        assert_eq!(tried, ["a", "b"], "拿到 Tier 40 後不再試 c");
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
        let sel = select(1000, ["x", "y"], |n| Some(Err(format!("{n} 壞了"))));
        assert!(matches!(sel, Selection::Failed(ref e) if e == "y 壞了"));

        let mut first = true;
        let sel = select(1000, ["x", "y"], |n| {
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
        let sel = select(1000, ["x", "y"], |_| {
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
        let sel = bisect(10_000, &levels, |q, step| {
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
        let sel = bisect(10_000, &levels, |q, _| Some(Ok(curve(q))));
        assert!(matches!(sel, Selection::Smaller(_)));
        assert_eq!(name(&sel), "q70");
    }

    #[test]
    fn bisect_larger_than_original_falls_back_to_smallest() {
        let sel = bisect(100, &[80, 90, 100], |q, _| Some(Ok(curve(q))));
        assert!(matches!(sel, Selection::Larger(_)));
        assert_eq!(name(&sel), "q80");
    }

    #[test]
    fn bisect_treats_error_as_not_good_enough() {
        let sel = bisect(10_000, &[60, 80, 90], |q, _| {
            if q == 80 {
                Some(Err("壞".into()))
            } else {
                Some(Ok(curve(q)))
            }
        });
        assert_eq!(name(&sel), "q90");
        let sel = bisect(10_000, &[80], |_, _| Some(Err("壞".into())));
        assert!(matches!(sel, Selection::Failed(ref e) if e == "壞"));
    }

    #[test]
    fn bisect_cancel_and_steps() {
        assert!(matches!(
            bisect(10, &[1, 2], |_: i32, _| None),
            Selection::Canceled
        ));
        assert_eq!(bisect_steps(0), 0);
        assert_eq!(bisect_steps(1), 1);
        assert_eq!(bisect_steps(9), 4);
        assert_eq!(bisect_steps(11), 4);
    }
}
