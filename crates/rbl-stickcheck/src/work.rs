//! One reader, many decoders. A stick is fastest when one file is read at a
//! time, and decoding is what needs the processor.

use std::sync::{mpsc, Mutex};

/// Takes each job from `jobs` on this thread, runs `work` on `workers` other
/// threads, and gives each result to `done` on this thread. At most
/// `workers + 1` jobs are held at once, so their files stay within memory.
/// Stops early, without starting another job, once `done` answers `false`.
pub(crate) fn each<J: Send, R: Send>(
    jobs: impl Iterator<Item = J>,
    workers: usize,
    work: impl Fn(J) -> R + Sync,
    mut done: impl FnMut(R) -> bool,
) {
    let workers = if workers == 0 { std::thread::available_parallelism().map_or(2, std::num::NonZero::get) } else { workers };
    let (give, take) = mpsc::sync_channel::<J>(1);
    let (answer, answers) = mpsc::channel::<R>();
    let take = Mutex::new(take);
    let work = &work;
    let take = &take;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let answer = answer.clone();
            scope.spawn(move || loop {
                let job = match take.lock() {
                    Ok(take) => take.recv(),
                    Err(_) => return,
                };
                let Ok(job) = job else { return };
                if answer.send(work(job)).is_err() {
                    return;
                }
            });
        }
        drop(answer);
        let mut go_on = true;
        for job in jobs {
            if give.send(job).is_err() {
                break;
            }
            while let Ok(result) = answers.try_recv() {
                go_on &= done(result);
            }
            if !go_on {
                break;
            }
        }
        drop(give);
        for result in answers {
            done(result);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_job_is_answered_once() {
        let mut seen = Vec::new();
        each(0..500_u32, 4, |n| n * 2, |n| {
            seen.push(n);
            true
        });
        seen.sort_unstable();
        assert_eq!(seen, (0..500).map(|n| n * 2).collect::<Vec<_>>());
    }

    #[test]
    fn stopping_starts_no_further_jobs() {
        let mut taken = 0;
        let mut seen = 0;
        each((0..10_000_u32).inspect(|_| taken += 1), 2, |n| n, |_| {
            seen += 1;
            seen < 5
        });
        assert!(taken < 100, "{taken} jobs were taken after the stop");
    }
}
