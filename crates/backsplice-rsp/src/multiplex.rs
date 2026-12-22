use crate::backend::ReplayBackend;
use crate::error::{RspError, RspResult};
use crate::types::{MAX_HW_WATCHPOINTS, StopReason, WatchpointSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiplexPassOutcome {
    pub armed: Vec<WatchpointSpec>,
    pub stop: StopReason,
    pub rr_event: Option<u64>,
    pub rr_ticks: Option<u64>,
    pub cleared_count: usize,
}

/// Multiplexes arbitrary numbers of candidate watchpoints across at most 4
/// concurrent x86 DR0..DR3 Z2 write-watchpoints per `vCont;bc` pass (INV-03).
#[derive(Debug, Default)]
pub struct WatchpointMultiplexer {
    total_passes: u32,
    max_observed_concurrent: u32,
}

impl WatchpointMultiplexer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn total_passes(&self) -> u32 {
        self.total_passes
    }

    pub fn max_observed_concurrent(&self) -> u32 {
        self.max_observed_concurrent
    }

    /// Arms up to `MAX_HW_WATCHPOINTS` (4) Z2 watchpoints, runs one `vCont;bc`
    /// pass, unconditionally clears every armed watchpoint with `z2` on stop,
    /// and queries `qRcmd` `"when"` and `"when-ticks"` unless replay hit begin.
    pub fn run_pass(
        &mut self,
        backend: &mut dyn ReplayBackend,
        candidates: &[WatchpointSpec],
    ) -> RspResult<MultiplexPassOutcome> {
        if candidates.is_empty() {
            return Err(RspError::InvalidWatchpoint(
                "cannot run watchpoint pass with zero targets".to_string(),
            ));
        }
        if candidates.len() > MAX_HW_WATCHPOINTS {
            return Err(RspError::WatchpointLimitExceeded {
                attempted: candidates.len(),
                max: MAX_HW_WATCHPOINTS,
            });
        }
        for spec in candidates {
            if spec.addr == 0 || spec.len == 0 {
                return Err(RspError::InvalidWatchpoint(format!(
                    "watchpoint addr=0x{:x} len={} must be non-zero",
                    spec.addr, spec.len
                )));
            }
        }

        let mut armed: Vec<WatchpointSpec> = Vec::with_capacity(candidates.len());
        for &spec in candidates {
            if let Err(err) = backend.set_write_watchpoint(spec) {
                for prev in armed.iter().rev() {
                    let _ = backend.clear_write_watchpoint(*prev);
                }
                return Err(err);
            }
            armed.push(spec);
        }

        let armed_len = armed.len() as u32;
        if armed_len > self.max_observed_concurrent {
            self.max_observed_concurrent = armed_len;
        }
        self.total_passes += 1;

        let stop_res = backend.reverse_continue();

        // Always clear every armed Z2 watchpoint via z2 on stop, even on error
        // or T05replaylog:begin; (INV-03).
        let mut cleared_count = 0usize;
        let mut clear_err: Option<RspError> = None;
        for spec in armed.iter().rev() {
            match backend.clear_write_watchpoint(*spec) {
                Ok(()) => cleared_count += 1,
                Err(e) => {
                    if clear_err.is_none() {
                        clear_err = Some(e);
                    }
                }
            }
        }

        let stop = stop_res?;
        if let Some(e) = clear_err {
            return Err(e);
        }

        let (rr_event, rr_ticks) = match stop {
            StopReason::ReplayLogBegin => (Some(0), Some(0)),
            _ => (
                Some(backend.query_when()?),
                Some(backend.query_when_ticks()?),
            ),
        };

        Ok(MultiplexPassOutcome {
            armed,
            stop,
            rr_event,
            rr_ticks,
            cleared_count,
        })
    }

    /// Splits an arbitrary candidate list into DR0..DR3 batches of at most 4
    /// entries, executing `run_pass` for each batch until all batches finish.
    pub fn split_batches(candidates: &[WatchpointSpec]) -> Vec<Vec<WatchpointSpec>> {
        candidates
            .chunks(MAX_HW_WATCHPOINTS)
            .map(|c| c.to_vec())
            .collect()
    }
}
