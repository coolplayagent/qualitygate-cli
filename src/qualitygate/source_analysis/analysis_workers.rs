//! Bounded CPU workers for independent snapshot facts; results keep input order.

use anyhow::{Result, bail};
use std::time::{Duration, Instant};

pub(crate) fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

pub(crate) fn check_deadline(deadline: Instant) -> Result<()> {
    if Instant::now() >= deadline {
        bail!("Rule analysis exceeded 30 seconds");
    }
    Ok(())
}

pub(crate) fn map<T: Sync, R: Send>(
    items: &[T],
    deadline: Instant,
    operation: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    map_with_jobs(items, jobs(items.len() >= 16), deadline, operation)
}

/// A few independent parses can dominate a check. Bound the amount of
/// source being parsed at once, including when only one file is very large.
pub(crate) fn map_sources<T: Sync, R: Send>(
    items: &[T],
    deadline: Instant,
    size: impl Fn(&T) -> usize,
    operation: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    if items.len() < 2 {
        return map_with_jobs(items, 1, deadline, operation);
    }
    let sizes: Vec<_> = items.iter().map(size).collect();
    let total = sizes.iter().copied().fold(0usize, usize::saturating_add);
    let largest = sizes.iter().copied().max().unwrap_or(0);
    let parallel = items.len() >= 16 || total >= 128 * 1024;
    let workers = jobs(parallel).min((4 * 1024 * 1024 / largest.max(1)).max(1));
    if workers < 2
        || items.len() <= workers
        || total < 128 * 1024
        || total == usize::MAX
        || sizes.iter().all(|&bytes| bytes == largest)
    {
        return map_with_jobs(items, workers, deadline, operation);
    }
    check_deadline(deadline)?;
    let ranges = source_ranges(&sizes, workers, total, largest);
    map_batches(ranges.into_iter().map(|r| &items[r]), deadline, operation)
}

/// Minimize the largest contiguous batch in bytes. Adjacent large files
/// otherwise all land on the same worker. For a given limit, packing each
/// batch greedily uses the fewest workers. Keep the original file order
/// both within batches and when selecting the first error.
fn source_ranges(
    sizes: &[usize],
    workers: usize,
    total: usize,
    largest: usize,
) -> Vec<std::ops::Range<usize>> {
    let mut low = largest.max(total.div_ceil(workers));
    let mut high = sizes
        .chunks(sizes.len().div_ceil(workers))
        .map(|chunk| chunk.iter().sum())
        .max()
        .unwrap_or(total);
    let mut ranges = Vec::with_capacity(workers);
    loop {
        let limit = low + (high - low) / 2;
        ranges.clear();
        let (mut start, mut bytes) = (0, 0);
        for (index, &size) in sizes.iter().enumerate() {
            if bytes + size > limit {
                ranges.push(start..index);
                if ranges.len() == workers {
                    break;
                }
                start = index;
                bytes = 0;
            }
            bytes += size;
        }
        if ranges.len() == workers {
            low = limit + 1;
        } else if limit == low {
            ranges.push(start..sizes.len());
            break;
        } else {
            high = limit;
        }
    }
    // If one file determines the byte limit, many tiny files can still
    // share a single batch. Split long runs without increasing that limit.
    while ranges.len() < workers.min(sizes.len()) {
        let (i, range) = ranges
            .iter()
            .enumerate()
            .max_by_key(|(_, r)| r.len())
            .unwrap();
        let mid = range.start + range.len() / 2;
        let tail = mid..range.end;
        ranges[i].end = mid;
        ranges.insert(i + 1, tail);
    }
    ranges
}

fn jobs(parallel: bool) -> usize {
    if parallel {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
    } else {
        1
    }
}

fn map_with_jobs<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    deadline: Instant,
    operation: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    if !(1..=4).contains(&jobs) {
        bail!("Rule analysis jobs must be 1..4");
    }
    let width = items.len().div_ceil(jobs).max(1);
    map_batches(items.chunks(width), deadline, operation)
}

fn map_batches<'a, T: Sync + 'a, R: Send>(
    batches: impl ExactSizeIterator<Item = &'a [T]>,
    deadline: Instant,
    operation: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let evaluate = |item: &T| {
        check_deadline(deadline)?;
        operation(item)
    };
    let results = if batches.len() < 2 {
        batches
            .flatten()
            .map(evaluate)
            .collect::<Result<Vec<_>>>()?
    } else {
        std::thread::scope(|scope| -> Result<Vec<R>> {
            let mut workers = Vec::new();
            let mut capacity = 0;
            for chunk in batches {
                capacity += chunk.len();
                let evaluate = &evaluate;
                workers.push(
                    std::thread::Builder::new()
                        .name("qualitygate-adapter".into())
                        .spawn_scoped(scope, move || {
                            chunk.iter().map(evaluate).collect::<Result<Vec<_>>>()
                        })?,
                );
            }
            // Join every worker before using any evidence, including on error.
            let batches: Vec<_> = workers
                .into_iter()
                .map(|worker| {
                    worker
                        .join()
                        .map_err(|_| anyhow::anyhow!("Rule analysis worker panicked"))
                        .and_then(|result| result)
                })
                .collect();
            let mut ordered = Vec::with_capacity(capacity);
            for batch in batches {
                ordered.extend(batch?);
            }
            Ok(ordered)
        })?
    };
    check_deadline(deadline)?;
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn workers_overlap_stay_bounded_and_preserve_order() {
        let barrier = Barrier::new(4);
        let active = AtomicUsize::new(0);
        let maximum = AtomicUsize::new(0);
        let items: Vec<_> = (0..64).collect();
        let results = map_with_jobs(&items, 4, deadline(), |item| {
            let count = active.fetch_add(1, Ordering::SeqCst) + 1;
            maximum.fetch_max(count, Ordering::SeqCst);
            if item % 16 == 0 {
                barrier.wait();
            }
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(item * 2)
        })
        .unwrap();
        assert_eq!(
            results,
            items.iter().map(|item| item * 2).collect::<Vec<_>>()
        );
        assert_eq!(maximum.load(Ordering::SeqCst), 4);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn source_batches_match_an_exhaustive_contiguous_partition_oracle() {
        for n in 1..=6 {
            for mut code in 0..3usize.pow(n) {
                let sizes: Vec<_> = (0..n)
                    .map(|_| {
                        let size = [0usize, 1, 10][code % 3];
                        code /= 3;
                        size
                    })
                    .collect();
                for workers in 1..=4 {
                    let ranges = source_ranges(
                        &sizes,
                        workers,
                        sizes.iter().sum(),
                        *sizes.iter().max().unwrap(),
                    );
                    assert_eq!(ranges.len(), workers.min(sizes.len()));
                    assert!(ranges.iter().all(|r| !r.is_empty()));
                    assert!(ranges.iter().cloned().flatten().eq(0..sizes.len()));
                    let largest = ranges
                        .into_iter()
                        .map(|r| sizes[r].iter().sum::<usize>())
                        .max()
                        .unwrap();
                    // Every bit is a possible boundary after that file.
                    let best = (0..1usize << (n - 1))
                        .filter(|cuts| cuts.count_ones() < workers as u32)
                        .map(|cuts| {
                            let (mut peak, mut sum) = (0, 0);
                            for (i, size) in sizes.iter().enumerate() {
                                sum += size;
                                peak = peak.max(sum);
                                if cuts & (1 << i) != 0 {
                                    sum = 0;
                                }
                            }
                            peak
                        })
                        .min()
                        .unwrap();
                    assert_eq!(largest, best, "{sizes:?} on {workers} workers");
                }
            }
        }
    }

    #[test]
    fn adjacent_large_sources_are_split_without_changing_failure_order() {
        let sizes = [786_432, 786_432, 786_432, 786_432, 700, 500, 600, 200];
        let ranges = source_ranges(&sizes, 4, sizes.iter().sum(), sizes[0]);
        assert_eq!(ranges, [0..1, 1..2, 2..3, 3..8]);
        let items: Vec<_> = (0..sizes.len()).collect();
        let size = |&index: &usize| sizes[index];
        assert_eq!(
            map_sources(&items, deadline(), size, |&i| Ok(i)).unwrap(),
            items
        );
        let failed = map_sources(&items, deadline(), size, |&i| {
            if i == 1 || i == 5 {
                bail!("invalid {i}");
            }
            Ok(i)
        });
        assert_eq!(failed.unwrap_err().to_string(), "invalid 1");
        assert!(map_sources(&items, Instant::now(), size, |&i| Ok(i)).is_err());
        assert!(
            map_sources(&items[..0], deadline(), size, |&i| Ok(i))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_small_batch_of_large_sources_preserves_order_limits_and_failures() {
        let items = [2, 1, 4, 3];
        for bytes in [0, 65_536, 5 * 1024 * 1024, usize::MAX] {
            let names = map_sources(
                &items,
                deadline(),
                |_| bytes,
                |&n| Ok((n, std::thread::current().id())),
            )
            .unwrap();
            assert_eq!(names.iter().map(|(n, _)| *n).collect::<Vec<_>>(), items);
            if bytes != 65_536 {
                assert!(
                    names
                        .iter()
                        .all(|(_, tid)| *tid == std::thread::current().id())
                );
            }
        }
        let failed = map_sources(
            &items,
            deadline(),
            |_| 65_536,
            |&item| {
                if item % 2 == 1 {
                    bail!("bad {item}");
                }
                Ok(item)
            },
        )
        .unwrap_err();
        assert_eq!(failed.to_string(), "bad 1");
    }

    #[test]
    fn failures_and_expiration_return_no_partial_evidence() {
        let items: Vec<_> = (0..64).collect();
        for jobs in [1, 4] {
            let error = map_with_jobs(&items, jobs, deadline(), |item| {
                if *item == 3 || *item == 17 {
                    bail!("bad {item}");
                }
                Ok(*item)
            })
            .unwrap_err();
            assert_eq!(error.to_string(), "bad 3");
            assert!(map_with_jobs(&items, jobs, Instant::now(), |item| Ok(*item)).is_err());
        }
        assert!(map_with_jobs(&items, 0, deadline(), |item| Ok(*item)).is_err());
        assert!(map_with_jobs(&items, 5, deadline(), |item| Ok(*item)).is_err());
        assert!(
            map_with_jobs(&items, 4, deadline(), |item| {
                if *item == 4 {
                    panic!("fixture panic");
                }
                Ok(*item)
            })
            .unwrap_err()
            .to_string()
            .contains("panicked")
        );
    }

    #[test]
    fn serial_and_parallel_java_parsing_agree_on_many_files() {
        let sources: Vec<_> = (0..256)
            .map(|index| {
                format!(
                    "class Case{index} {{ @Test void should_work_when_ready() {{ check({index}); }} }}"
                )
            })
            .collect();
        let parse = |source: &String| {
            Ok(
                crate::source_analysis::syntax::parse("Case.java", source.as_bytes())?
                    .unwrap()
                    .tests
                    .into_iter()
                    .map(|test| (test.symbol, test.body_digest))
                    .collect::<Vec<_>>(),
            )
        };
        let serial_started = Instant::now();
        let serial = map_with_jobs(&sources, 1, deadline(), parse).unwrap();
        let serial_time = serial_started.elapsed();
        let parallel_started = Instant::now();
        let parallel = map_with_jobs(&sources, 4, deadline(), parse).unwrap();
        let parallel_time = parallel_started.elapsed();
        assert_eq!(serial, parallel);
        assert!(serial_time < Duration::from_secs(30));
        assert!(parallel_time < Duration::from_secs(30));
        eprintln!(
            "256 changed Java syntax files: serial={serial_time:?} parallel={parallel_time:?}; shared host, no speedup threshold"
        );
    }
}
