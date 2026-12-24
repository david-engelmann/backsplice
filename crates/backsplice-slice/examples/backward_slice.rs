use std::path::Path;

use backsplice_slice::slice_transcript_file;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let trace_path = Path::new("fixtures/native-bug-suite/bug01_silent_nan/trace.json");
    let dag = slice_transcript_file(trace_path, None, None, 32)?;
    let root = dag
        .divergence_roots()
        .into_iter()
        .next()
        .ok_or("no divergence root found")?;
    println!(
        "target={} nodes={} passes={} max_concurrent={} filtered_shims={} root_event={} root_symbol={}",
        dag.target_summary,
        dag.nodes.len(),
        dag.watchpoint_passes,
        dag.max_concurrent_watchpoints,
        root.filtered_shim_frames,
        root.coord.rr_event,
        root.symbol
    );
    Ok(())
}
