//! Dependency-free network-state kernel shared by execution and Kani proofs.

pub(super) const MAX_AGE: u16 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(kani), derive(serde::Serialize))]
#[cfg_attr(all(not(kani), feature = "mcp"), derive(schemars::JsonSchema))]
#[cfg_attr(not(kani), serde(rename_all = "SCREAMING_SNAKE_CASE"))]
pub enum State {
    Healthy,
    Degraded,
    Unknown,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(kani), derive(serde::Serialize))]
#[cfg_attr(all(not(kani), feature = "mcp"), derive(schemars::JsonSchema))]
#[cfg_attr(not(kani), serde(deny_unknown_fields))]
pub struct Counts {
    pub healthy: u32,
    pub failed: u32,
    pub unknown: u32,
}

// Precondition: present up/probe samples have passed binary-value validation.
pub(super) fn classify_target(
    up: Option<f64>,
    probe: Option<f64>,
    timestamp: Option<f64>,
    at: f64,
) -> State {
    match (up, probe, timestamp) {
        (Some(1.), Some(probe), Some(ts)) if (0.0..=f64::from(MAX_AGE)).contains(&(at - ts)) => {
            if probe == 1. {
                State::Healthy
            } else {
                State::Degraded
            }
        }
        _ => State::Unknown,
    }
}

impl Counts {
    pub(super) fn record(&mut self, state: State) {
        match state {
            State::Healthy => self.healthy += 1,
            State::Degraded => self.failed += 1,
            State::Unknown => self.unknown += 1,
        }
    }
    pub(super) fn state(&self) -> State {
        if self.failed != 0 {
            State::Degraded
        } else if self.unknown != 0 || self.healthy == 0 {
            State::Unknown
        } else {
            State::Healthy
        }
    }
}
