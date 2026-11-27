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

/// 逐一跑試轉並挑選。`run` 回傳 `None` 代表已取消。
pub fn select<I, F>(orig_bytes: u64, trials: I, mut run: F) -> Selection
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Option<Result<Candidate, String>>,
{
    let mut best: Option<Candidate> = None;
    let mut fallback: Option<Candidate> = None;
    let mut last_error = String::from("沒有可用的試轉參數");

    for trial in trials {
        let cand = match run(trial) {
            None => return Selection::Canceled,
            Some(Err(e)) => {
                last_error = e;
                continue;
            }
            Some(Ok(c)) => c,
        };
        let size = cand.data.len() as u64;
        if size < orig_bytes {
            let better = match &best {
                None => true,
                Some(b) => {
                    cand.tier > b.tier || (cand.tier == b.tier && cand.data.len() < b.data.len())
                }
            };
            if better {
                best = Some(cand);
            }
            if best.as_ref().is_some_and(|b| b.tier == 40) {
                break;
            }
        } else if fallback
            .as_ref()
            .is_none_or(|f| cand.data.len() < f.data.len())
        {
            fallback = Some(cand);
        }
    }

    match (best, fallback) {
        (Some(b), _) => Selection::Smaller(b),
        (None, Some(f)) => Selection::Larger(f),
        (None, None) => Selection::Failed(last_error),
    }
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
}
