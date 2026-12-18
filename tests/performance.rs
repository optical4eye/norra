use norra::{
    metrics::{Process, ProcessId, Snapshot},
    process_ui::{ProcessUi, Sort, items},
};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

#[test]
#[ignore = "manual timing on a release build"]
fn process_search_sort_and_cached_access() {
    const RUNS: u32 = 100;
    for count in [1_000u32, 5_000, 10_000] {
        let processes = (0..count)
            .map(|i| {
                let name = if i % 4 == 0 { "Helper" } else { "Worker" };
                Process {
                    parent_pid: if i == 0 { 0 } else { (i - 1) / 4 + 10 },
                    id: ProcessId {
                        pid: i + 10,
                        started: 1,
                    },
                    user: Some("user".into()),
                    command: format!("{name}-{:05}", i * 7919 % count),
                    cpu_ns: None,
                    cpu_percent: None,
                    memory_bytes: None,
                    disk_bytes: None,
                }
            })
            .collect();
        let mut sample = Snapshot {
            processes,
            ..Default::default()
        };
        for (sort, query, tree, expected) in [
            (Sort::Cpu, "", false, count),
            (Sort::Cpu, "", true, count),
            (Sort::Cpu, "helper", false, count / 4),
            (Sort::Command, "", false, count),
            (Sort::Command, "helper", false, count / 4),
        ] {
            let mut ui = ProcessUi::default();
            if tree {
                ui.toggle_tree();
            }
            ui.preferences.sort = sort;
            ui.query = query.into();
            let start = Instant::now();
            for tick in 0..RUNS {
                sample.sampled_at = Some(start + Duration::from_secs(u64::from(tick)));
                assert_eq!(black_box(items(&ui, &sample)).len(), expected as usize);
            }
            let rebuild = start.elapsed() / RUNS;
            let cached_start = Instant::now();
            for _ in 0..RUNS {
                let rows = items(&ui, black_box(&sample)).take(30);
                for process in rows {
                    black_box(process.id);
                }
            }
            let cached = cached_start.elapsed() / RUNS;
            println!(
                "{count} processes, tree={tree}, sort={sort:?}, query={query:?}, rebuild={rebuild:?}, cached 30 rows={cached:?}"
            );
        }
    }
}
