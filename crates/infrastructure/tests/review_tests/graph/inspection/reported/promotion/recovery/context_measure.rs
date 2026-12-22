//! Comparison inputs also run on the M12F.2 source tree.
use super::*;

pub(super) fn compare(revisions: [&Run; 3], review: &axiom_infrastructure::inspection::Review) {
    for (index, run) in revisions.into_iter().enumerate() {
        let request = &run.implementation.as_ref().unwrap().request;
        let prompt = request.prompt();
        let unique: std::collections::BTreeSet<_> = request.repair_defects.iter().collect();
        assert_eq!(unique.len(), 3);
        if index > 0 && std::env::var_os("AXIOM_M12F3_BASELINE").is_none() {
            assert!(prompt.contains(FILE));
            assert!(prompt.contains(&format!("Prior correction batches: {}.", index - 1)));
            assert!(prompt.contains("prior attempts: 0"));
            assert!(prompt.contains(if index == 1 {
                "Functional Defect "
            } else {
                "Regression Defect "
            }));
        }
        let mut seen = std::collections::BTreeSet::new();
        let duplicate_line_bytes: usize = prompt
            .split_inclusive('\n')
            .filter(|s| !s.trim().is_empty() && !seen.insert(*s))
            .map(str::len)
            .sum();
        println!(
            "CONTEXT recovery-{index} request_bytes={} duplicate_line_bytes={duplicate_line_bytes} criteria={} starts=1",
            prompt.len(),
            unique.len(),
        );
    }
    assert_eq!(review.candidate().plan.tasks[1].checks.len(), 5);
    println!("CONTEXT recovery-suite runs=3 checks_per_run=5 review_starts=1");
}
