//! Bounded parallel snapshot I/O with ordered results and a shared deadline.

use super::File;
use anyhow::{Result, bail};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

pub(super) fn map<R: Send>(
    files: &BTreeMap<String, File>,
    deadline: Instant,
    timeout: &str,
    operation: impl Fn(&str, &File) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    map_indexed(
        files,
        deadline,
        timeout,
        4,
        |_| true,
        |_, name, file| operation(name, file),
    )
}

/// Indices are positions in the immutable input map, independent of scheduling.
pub(super) fn map_indexed<R: Send>(
    files: &BTreeMap<String, File>,
    deadline: Instant,
    timeout: &str,
    jobs: usize,
    selected: impl Fn(usize) -> bool,
    operation: impl Fn(usize, &str, &File) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    if files.len() > super::MAX_FILES {
        bail!("Snapshot I/O exceeds the file-count limit");
    }
    if !(1..=4).contains(&jobs) {
        bail!("Snapshot I/O requires one to four workers");
    }
    let evaluate = |(index, (name, file)): &(usize, (&String, &File))| {
        if Instant::now() >= deadline {
            bail!("{timeout}");
        }
        operation(*index, name, file)
    };
    if jobs == 1 {
        let ready = files
            .iter()
            .enumerate()
            .filter(|(i, _)| selected(*i))
            .map(|item| evaluate(&item))
            .collect::<Result<Vec<_>>>()?;
        if Instant::now() >= deadline {
            bail!("{timeout}");
        }
        return Ok(ready);
    }
    let files: Vec<_> = files
        .iter()
        .enumerate()
        .filter(|(i, _)| selected(*i))
        .collect();
    let results = if files.len() < 64 {
        files.iter().map(evaluate).collect::<Result<Vec<_>>>()?
    } else {
        // Fetch small contiguous batches so slower cores and large files do
        // not hold up an entire fixed partition of a large snapshot.
        let batch_size = files.len().div_ceil(jobs).min(128);
        let next = AtomicUsize::new(0);
        let work = || {
            let mut batches = Vec::new();
            loop {
                let start = next.fetch_add(batch_size, Ordering::Relaxed);
                if start >= files.len() {
                    break;
                }
                let end = (start + batch_size).min(files.len());
                let batch = files[start..end]
                    .iter()
                    .map(evaluate)
                    .collect::<Result<Vec<_>>>();
                let failed = batch.is_err();
                batches.push((start, batch));
                if failed {
                    break;
                }
            }
            batches
        };
        std::thread::scope(|scope| -> Result<Vec<R>> {
            let mut workers = Vec::new();
            for _ in 0..jobs {
                workers.push(
                    std::thread::Builder::new()
                        .name("qualitygate-snapshot-io".into())
                        .spawn_scoped(scope, work)?,
                );
            }
            // Finish every worker before propagating errors or dropping its workspace.
            let joined: Vec<_> = workers.into_iter().map(|worker| worker.join()).collect();
            let mut batches = Vec::new();
            for worker in joined {
                batches
                    .extend(worker.map_err(|_| anyhow::anyhow!("Snapshot I/O worker panicked"))?);
            }
            batches.sort_unstable_by_key(|b| b.0);
            let mut results = Vec::with_capacity(files.len());
            for (_, batch) in batches {
                results.extend(batch?);
            }
            Ok(results)
        })?
    };
    if Instant::now() >= deadline {
        bail!("{timeout}");
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Barrier, time::Duration};

    #[test]
    fn dynamic_batches_preserve_indices_and_report_the_first_failed_path() {
        let files = (0..2_051)
            .map(|i| {
                (
                    format!("input-{i:04}"),
                    File {
                        bytes: i.to_string().into_bytes(),
                        executable: false,
                    },
                )
            })
            .collect();
        let deadline = || Instant::now() + Duration::from_secs(5);
        let indexes = map_indexed(
            &files,
            deadline(),
            "expired",
            4,
            |_| true,
            |index, name, file| {
                assert_eq!(index.to_string().as_bytes(), file.bytes);
                assert_eq!(name, format!("input-{index:04}"));
                Ok(index)
            },
        )
        .unwrap();
        assert_eq!(indexes, (0..files.len()).collect::<Vec<_>>());
        for jobs in [1, 2, 4] {
            let selected = map_indexed(
                &files,
                deadline(),
                "expired",
                jobs,
                |index| index % 5 == 2,
                |index, _, file| {
                    assert_eq!(file.bytes, index.to_string().as_bytes());
                    Ok(index)
                },
            )
            .unwrap();
            assert_eq!(selected, (2..files.len()).step_by(5).collect::<Vec<_>>());
            assert!(
                map_indexed(
                    &files,
                    Instant::now(),
                    "expired",
                    jobs,
                    |_| false,
                    |_, _, _| Ok(())
                )
                .is_err()
            );
        }
        for jobs in [0, 5] {
            assert!(
                map_indexed(
                    &files,
                    deadline(),
                    "expired",
                    jobs,
                    |_| true,
                    |_, _, _| Ok(())
                )
                .is_err()
            );
        }
        let error = map_indexed(
            &files,
            deadline(),
            "expired",
            4,
            |_| true,
            |index, name, _| {
                if matches!(index, 100 | 128 | 721 | 2000) {
                    bail!("invalid {name}");
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "invalid input-0100");
        assert!(
            map_indexed(
                &BTreeMap::new(),
                Instant::now(),
                "expired",
                4,
                |_| true,
                |_, _, _| Ok(())
            )
            .is_err()
        );
    }

    #[test]
    fn workers_overlap_keep_order_and_never_return_partial_results() {
        let files = (0..64)
            .map(|index| {
                (
                    format!("{index:02}"),
                    File {
                        bytes: vec![],
                        executable: false,
                    },
                )
            })
            .collect();
        let deadline = || Instant::now() + Duration::from_secs(5);
        let barrier = Barrier::new(4);
        let result = map(&files, deadline(), "expired", |name, _| {
            let index = name.parse::<usize>()?;
            if index % 16 == 0 {
                barrier.wait();
            }
            Ok(index)
        })
        .unwrap();
        assert_eq!(result, (0..64).collect::<Vec<_>>());
        assert!(map(&files, Instant::now(), "expired", |_, _| Ok(())).is_err());
        assert!(
            map(&files, deadline(), "expired", |name, _| {
                if name == "17" {
                    bail!("unreadable input");
                }
                Ok(())
            })
            .is_err()
        );
        assert!(
            map(&files, deadline(), "expired", |name, _| {
                if name == "17" {
                    panic!("fixture worker failure");
                }
                Ok(())
            })
            .unwrap_err()
            .to_string()
            .contains("panicked")
        );
    }
}
