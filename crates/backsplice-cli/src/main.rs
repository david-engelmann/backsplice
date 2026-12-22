use std::path::PathBuf;
use std::time::Instant;

use backsplice_core::{
    CausalProvenanceDag, dag_to_ipc_stream_bytes, write_ipc_file, write_ipc_stream,
};
use backsplice_cpython::match_libpython_binary;
use backsplice_mcp::run_stdio_server;
use backsplice_slice::{
    audit_fixture_suite, diff_run_files, inspect_transcript_event, slice_transcript_file,
};
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "backsplice",
    version,
    about = "Stateless cross-runtime dynamic backward dataflow slicer and twin-trace divergence debugger"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Json,
    Text,
    Dot,
    Mermaid,
    Arrow,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run a stateless backward dataflow slice on a recorded RSP transcript
    Slice {
        #[arg(long)]
        transcript: PathBuf,
        #[arg(long)]
        addr: Option<String>,
        #[arg(long)]
        len: Option<u32>,
        #[arg(long, default_value_t = 32)]
        max_depth: u32,
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Align FFI landmarks and bisect earliest root causal write across twin runs
    DiffRuns {
        #[arg(long = "pass")]
        pass_trace: PathBuf,
        #[arg(long = "fail")]
        fail_trace: PathBuf,
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Inspect stitched DWARF v5 + CPython 3.12..3.14t frames in a transcript
    Inspect {
        #[arg(long)]
        transcript: PathBuf,
        #[arg(long)]
        event: Option<u64>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
    },
    /// Export a CausalProvenanceDag JSON file to backsplice.causal_dag.v1 Arrow IPC
    Export {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = false)]
        stream: bool,
    },
    /// Run the stateless stdio MCP JSON-RPC 2.0 server
    Mcp,
    /// Audit all cross-FFI bug fixtures in fixtures/native-bug-suite/
    AuditSuite {
        #[arg(long, default_value = "fixtures/native-bug-suite")]
        dir: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Measure deterministic local slicing, diffing, and Arrow IPC latency
    Bench {
        #[arg(long, default_value = "fixtures/native-bug-suite")]
        dir: PathBuf,
        #[arg(long, default_value_t = 200)]
        iterations: usize,
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Match a shared library or static binary path against CPython 3.12..3.19t patterns
    CheckLibpython { path: String },
}

fn parse_hex_opt(raw: Option<String>) -> Result<Option<u64>, String> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let stripped = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(&s);
    u64::from_str_radix(stripped, 16)
        .map(Some)
        .map_err(|e| format!("invalid hex address '{s}': {e}"))
}

fn format_dag_text(dag: &CausalProvenanceDag) -> String {
    let mut out = format!(
        "DAG: {} (nodes={}, edges={}, wp_passes={}, max_wp={}, hit_replay_begin={})\n",
        dag.target_summary,
        dag.nodes.len(),
        dag.edges.len(),
        dag.watchpoint_passes,
        dag.max_concurrent_watchpoints,
        dag.hit_replay_begin
    );
    for n in &dag.nodes {
        let marker = if n.is_divergence_root { " [ROOT]" } else { "" };
        out.push_str(&format!(
            "  #{} ev={} ticks={} [{}] {} ({}:{}) addr=0x{:x} {} -> {}{}\n",
            n.node_id,
            n.coord.rr_event,
            n.coord.rr_ticks,
            n.runtime_kind.as_str(),
            n.symbol,
            n.file,
            n.line,
            n.coord.watched_addr,
            n.value_before,
            n.value_after,
            marker
        ));
        for local in &n.python_locals {
            out.push_str(&format!(
                "      local {}: {} = {} ({} raw={})\n",
                local.name, local.type_name, local.repr, local.slot_kind, local.raw_stackref_hex
            ));
        }
    }
    out
}

fn write_or_print(content: &str, out: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = out {
        std::fs::write(path, content)?;
    } else {
        print!("{content}");
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Slice {
            transcript,
            addr,
            len,
            max_depth,
            format,
            out,
        } => {
            let parsed_addr = parse_hex_opt(addr)?;
            let dag = slice_transcript_file(&transcript, parsed_addr, len, max_depth)?;
            match format {
                OutputFormat::Json => {
                    write_or_print(&format!("{}\n", serde_json::to_string_pretty(&dag)?), out)?;
                }
                OutputFormat::Text => write_or_print(&format_dag_text(&dag), out)?,
                OutputFormat::Dot => write_or_print(&dag.to_dot(), out)?,
                OutputFormat::Mermaid => write_or_print(&dag.to_mermaid(), out)?,
                OutputFormat::Arrow => {
                    let target = out.ok_or("--out is required for --format arrow")?;
                    write_ipc_file(&dag, &target)?;
                }
            }
        }
        Commands::DiffRuns {
            pass_trace,
            fail_trace,
            format,
            out,
        } => {
            let report = diff_run_files(&pass_trace, &fail_trace)?;
            match format {
                OutputFormat::Json => {
                    write_or_print(
                        &format!("{}\n", serde_json::to_string_pretty(&report)?),
                        out,
                    )?;
                }
                OutputFormat::Text => {
                    let mut text = format!(
                        "diff-runs: {} vs {}\ndiverged: {} class: {:?}\nearliest landmark: {} slot: {}\npass: {} | fail: {}\naligned prefix landmarks: {}\n",
                        report.pass_label,
                        report.fail_label,
                        report.diverged,
                        report.divergence_class,
                        report.earliest_landmark,
                        report.earliest_slot,
                        report.pass_value,
                        report.fail_value,
                        report.aligned_prefix_len
                    );
                    text.push_str(&format_dag_text(&report.dag));
                    write_or_print(&text, out)?;
                }
                OutputFormat::Dot => write_or_print(&report.dag.to_dot(), out)?,
                OutputFormat::Mermaid => write_or_print(&report.dag.to_mermaid(), out)?,
                OutputFormat::Arrow => {
                    let target = out.ok_or("--out is required for --format arrow")?;
                    write_ipc_file(&report.dag, &target)?;
                }
            }
        }
        Commands::Inspect {
            transcript,
            event,
            format,
        } => {
            let stacks = inspect_transcript_event(&transcript, event)?;
            match format {
                OutputFormat::Text => {
                    for (ev, sym, stack) in stacks {
                        println!(
                            "event={ev} sym={sym} filtered_shims={} py_ver={:?} free_threaded={:?}",
                            stack.filtered_shim_frames,
                            stack.python_version_hex,
                            stack.free_threaded
                        );
                        for nf in stack.native_frames {
                            println!(
                                "  [native/{}] {} ({}:{}) ip=0x{:x}",
                                nf.runtime_kind.as_str(),
                                nf.symbol,
                                nf.file,
                                nf.line,
                                nf.ip
                            );
                        }
                        for pf in stack.python_frames {
                            println!(
                                "  [python] {} ({}:{}) owner={}",
                                pf.qualname, pf.filename, pf.firstlineno, pf.owner
                            );
                            for l in pf.locals {
                                println!("    {} = {} ({})", l.name, l.repr, l.slot_kind);
                            }
                        }
                    }
                }
                _ => {
                    let json_val: Vec<_> = stacks
                        .into_iter()
                        .map(|(ev, sym, stack)| {
                            serde_json::json!({
                                "rr_event": ev,
                                "symbol": sym,
                                "stack": stack
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&json_val)?);
                }
            }
        }
        Commands::Export { input, out, stream } => {
            let raw = std::fs::read_to_string(&input)?;
            let dag: CausalProvenanceDag = serde_json::from_str(&raw)?;
            dag.validate()?;
            if stream {
                write_ipc_stream(&dag, &out)?;
            } else {
                write_ipc_file(&dag, &out)?;
            }
            println!(
                "Exported {} nodes to {} ({})",
                dag.nodes.len(),
                out.display(),
                dag.schema_version
            );
        }
        Commands::Mcp => {
            run_stdio_server()?;
        }
        Commands::AuditSuite { dir, out } => {
            let results = audit_fixture_suite(&dir)?;
            let all_ok = results.iter().all(|r| r.passed);
            let json_str = format!("{}\n", serde_json::to_string_pretty(&results)?);
            write_or_print(&json_str, out)?;
            if !all_ok {
                std::process::exit(1);
            }
        }
        Commands::Bench {
            dir,
            iterations,
            json,
        } => {
            let manifests = backsplice_slice::list_fixture_manifests(&dir)?;
            let mut rows = Vec::new();
            for (path_str, m) in manifests {
                let fdir = PathBuf::from(&path_str);
                let mut total_ipc_bytes = 0usize;
                let mut nodes = 0usize;
                let mut passes = 0u32;
                let start = Instant::now();
                for _ in 0..iterations {
                    if m.mode == "slice" {
                        let rel = m.transcript.as_deref().unwrap_or("trace.json");
                        let dag = slice_transcript_file(&fdir.join(rel), None, None, 32)?;
                        nodes = dag.nodes.len();
                        passes = dag.watchpoint_passes;
                        total_ipc_bytes = dag_to_ipc_stream_bytes(&dag)?.len();
                    } else {
                        let p_rel = m.pass_trace.as_deref().unwrap_or("pass.json");
                        let f_rel = m.fail_trace.as_deref().unwrap_or("fail.json");
                        let rep = diff_run_files(&fdir.join(p_rel), &fdir.join(f_rel))?;
                        nodes = rep.dag.nodes.len();
                        total_ipc_bytes = dag_to_ipc_stream_bytes(&rep.dag)?.len();
                    }
                }
                let elapsed_us = start.elapsed().as_micros() as f64;
                let per_iter_us = elapsed_us / (iterations.max(1) as f64);
                rows.push(serde_json::json!({
                    "fixture": m.id,
                    "mode": m.mode,
                    "iterations": iterations,
                    "nodes": nodes,
                    "watchpoint_passes": passes,
                    "arrow_ipc_stream_bytes": total_ipc_bytes,
                    "mean_latency_us": (per_iter_us * 100.0).round() / 100.0,
                }));
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                println!(
                    "{:<34} {:<6} {:>6} {:>6} {:>10} {:>12}",
                    "fixture", "mode", "nodes", "passes", "ipc_bytes", "mean_us"
                );
                for r in rows {
                    println!(
                        "{:<34} {:<6} {:>6} {:>6} {:>10} {:>12.2}",
                        r["fixture"].as_str().unwrap_or(""),
                        r["mode"].as_str().unwrap_or(""),
                        r["nodes"].as_u64().unwrap_or(0),
                        r["watchpoint_passes"].as_u64().unwrap_or(0),
                        r["arrow_ipc_stream_bytes"].as_u64().unwrap_or(0),
                        r["mean_latency_us"].as_f64().unwrap_or(0.0),
                    );
                }
            }
        }
        Commands::CheckLibpython { path } => match match_libpython_binary(&path) {
            Some(m) => println!("{}", serde_json::to_string_pretty(&m)?),
            None => {
                eprintln!("No match for CPython 3.12..3.19t pattern: {path}");
                std::process::exit(1);
            }
        },
    }
    Ok(())
}
