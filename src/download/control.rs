use crate::AppResult;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const ACTIVE: u8 = 0;
const CANCELED: u8 = 1;
const COMMITTING: u8 = 2;
const FINISHED: u8 = 3;
const UNKNOWN: u8 = 255;

#[derive(Clone, Default)]
pub struct Control(Arc<State>);

#[derive(Default)]
struct State {
    phase: AtomicU8,
    percent: AtomicU8,
}

#[derive(Debug)]
pub struct Canceled;
impl std::fmt::Display for Canceled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("다운로드가 취소됐습니다.")
    }
}
impl std::error::Error for Canceled {}

impl Control {
    pub fn cancel(&self) {
        let _ =
            self.0
                .phase
                .compare_exchange(ACTIVE, CANCELED, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn check(&self) -> AppResult<()> {
        if self.0.phase.load(Ordering::Acquire) == CANCELED {
            Err(Canceled.into())
        } else {
            Ok(())
        }
    }
    pub fn percent(&self) -> Option<u8> {
        let value = self.0.percent.load(Ordering::Relaxed);
        (value != UNKNOWN).then_some(value)
    }
    pub(super) fn report(&self, received: u64, total: Option<u64>, complete: bool) {
        let percent = if complete {
            100
        } else {
            total.filter(|total| *total > 0).map_or(UNKNOWN, |total| {
                (received.saturating_mul(100) / total).min(99) as u8
            })
        };
        self.0.percent.store(percent, Ordering::Relaxed);
    }

    pub(crate) fn commit<T>(&self, publish: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
        self.0
            .phase
            .compare_exchange(ACTIVE, COMMITTING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Canceled)?;
        let result = publish();
        self.0.phase.store(FINISHED, Ordering::Release);
        result
    }
}
