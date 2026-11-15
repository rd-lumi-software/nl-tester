#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchRecord {
    pub operation_id: String,
    pub planned_at_ms: u64,
    pub dispatched_at_ms: u64,
    pub completed_at_ms: u64,
    pub lateness_ms: u64,
    pub error: Option<String>,
}

/// Computes the next eligible dispatch tick from its planned offset and the
/// minimum cadence after the previous actual dispatch.
pub fn eligible_dispatch_at_ms(
    planned_at_ms: u64,
    last_dispatch_at_ms: Option<u64>,
    interval_ms: u64,
) -> u64 {
    last_dispatch_at_ms
        .map(|last| planned_at_ms.max(last.saturating_add(interval_ms)))
        .unwrap_or(planned_at_ms)
}

/// Clock seam used by the scheduler. Local tests advance virtual time; a runtime
/// clock can implement the same contract without coupling cadence to response time.
pub trait DispatchClock {
    fn now_ms(&self) -> u64;
    fn advance_to_ms(&mut self, at_ms: u64);
}

/// One dispatch attempt. The returned duration models request time and is not
/// used as the interval for the next planned tick.
pub trait DispatchAdapter {
    fn dispatch(&mut self, operation_id: &str, at_ms: u64) -> Result<u64, String>;
}

pub fn dispatch_sequence<C: DispatchClock, A: DispatchAdapter>(
    operation_ids: &[String],
    interval_ms: u64,
    clock: &mut C,
    adapter: &mut A,
) -> Vec<DispatchRecord> {
    assert!(interval_ms > 0, "validated interval must be positive");
    let start_ms = clock.now_ms();
    let mut last_dispatch_at: Option<u64> = None;
    let mut records = Vec::with_capacity(operation_ids.len());

    for (index, operation_id) in operation_ids.iter().enumerate() {
        let planned_at_ms = start_ms.saturating_add((index as u64).saturating_mul(interval_ms));
        let eligible_at = eligible_dispatch_at_ms(planned_at_ms, last_dispatch_at, interval_ms);
        if clock.now_ms() < eligible_at {
            clock.advance_to_ms(eligible_at);
        }
        let dispatched_at_ms = clock.now_ms().max(eligible_at);
        let result = adapter.dispatch(operation_id, dispatched_at_ms);
        let (duration_ms, error) = match result {
            Ok(duration_ms) => (duration_ms, None),
            Err(error) => (0, Some(error)),
        };
        let completed_at_ms = dispatched_at_ms.saturating_add(duration_ms);
        clock.advance_to_ms(completed_at_ms);
        last_dispatch_at = Some(dispatched_at_ms);
        records.push(DispatchRecord {
            operation_id: operation_id.clone(),
            planned_at_ms,
            dispatched_at_ms,
            completed_at_ms,
            lateness_ms: dispatched_at_ms.saturating_sub(planned_at_ms),
            error,
        });
    }
    records
}
