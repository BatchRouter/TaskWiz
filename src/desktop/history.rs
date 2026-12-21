use super::*;

#[derive(Default)]
pub struct Usage {
    pub totals: [u64; 3],
    pub peak: u64,
}

pub fn record(apps: &mut HashMap<String, Usage>, previous: Option<&Snapshot>, current: &Snapshot) {
    let prior: HashMap<_, _> = previous
        .into_iter()
        .flat_map(|s| &s.tasks)
        .map(|t| (t.id, t))
        .collect();
    for task in &current.tasks {
        let app = apps.entry(task.name.clone()).or_default();
        app.peak = app.peak.max(task.memory);
        if task.id.started != 0
            && let Some(old) = prior.get(&task.id)
            && old.name == task.name
        {
            for ((total, new), before) in app.totals.iter_mut().zip(task.totals).zip(old.totals) {
                *total = total.saturating_add(new.saturating_sub(before));
            }
        }
    }
}

#[test]
fn does_not_charge_reused_pids_or_counter_resets() {
    let mut apps = HashMap::new();
    let mut old = crate::demo_snapshot(10);
    let next = crate::demo_snapshot(11);
    old.tasks[0].id.started += 1;
    old.tasks[1].totals[0] = u64::MAX;
    record(&mut apps, Some(&old), &next);
    assert_eq!(apps["BenchWiz"].totals, [0; 3]);
    assert_eq!(apps["ZipWiz"].totals[0], 0);
    assert_eq!(apps["ChatGPT"].totals[0], 500);
}
