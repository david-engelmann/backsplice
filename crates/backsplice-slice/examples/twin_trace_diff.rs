use std::path::Path;

use backsplice_slice::diff_run_files;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pass_path = Path::new("fixtures/native-bug-suite/bug05_batch_float_divergence/pass.json");
    let fail_path = Path::new("fixtures/native-bug-suite/bug05_batch_float_divergence/fail.json");
    let report = diff_run_files(pass_path, fail_path)?;
    println!(
        "diverged={} earliest_slot={} class={:?} pass_value={} fail_value={} nodes={}",
        report.diverged,
        report.earliest_slot,
        report.divergence_class,
        report.pass_value,
        report.fail_value,
        report.dag.nodes.len()
    );
    Ok(())
}
