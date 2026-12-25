//! Model-check the exact source file used by the native Network consumer.
#[path = "../src/network_state.rs"]
mod kernel;
use kernel::{Counts, State, classify_target};

#[kani::proof]
fn target_partition() {
    let up: Option<f64> = kani::any();
    let probe: Option<f64> = kani::any();
    let timestamp: Option<f64> = kani::any();
    let at: f64 = kani::any();
    kani::assume(at.is_finite());
    kani::assume(timestamp.is_none_or(f64::is_finite));
    kani::assume(up.is_none_or(|x| x == 0. || x == 1.));
    kani::assume(probe.is_none_or(|x| x == 0. || x == 1.));
    let valid = up == Some(1.)
        && timestamp.is_some_and(|t| {
            let age = at - t;
            age >= 0. && age <= 300.
        });
    let pass = valid && probe == Some(1.);
    let fail = valid && probe == Some(0.);
    let result = classify_target(up, probe, timestamp, at);
    assert_eq!(result == State::Healthy, pass);
    assert_eq!(result == State::Degraded, fail);
    assert_eq!(result == State::Unknown, !pass && !fail);

    // These witnesses guard against a vacuous implication caused by the assumptions.
    let age = timestamp.map(|t| at - t);
    kani::cover!(result == State::Healthy, "witness.target.healthy");
    kani::cover!(result == State::Degraded, "witness.target.degraded");
    kani::cover!(result == State::Unknown, "witness.target.unknown");
    kani::cover!(
        age == Some(0.) && result == State::Healthy,
        "witness.target.age0.healthy"
    );
    kani::cover!(
        age == Some(0.) && result == State::Degraded,
        "witness.target.age0.degraded"
    );
    kani::cover!(
        age == Some(300.) && result == State::Healthy,
        "witness.target.age300.healthy"
    );
    kani::cover!(
        age == Some(300.) && result == State::Degraded,
        "witness.target.age300.degraded"
    );
    kani::cover!(
        up == Some(1.)
            && probe == Some(1.)
            && age.is_some_and(|a| a.is_finite() && a > 300.)
            && result == State::Unknown,
        "witness.target.stale"
    );
    kani::cover!(
        up == Some(1.)
            && probe == Some(0.)
            && age.is_some_and(|a| a.is_finite() && a < 0.)
            && result == State::Unknown,
        "witness.target.future"
    );
    kani::cover!(
        up == Some(1.)
            && probe == Some(1.)
            && age == Some(f64::INFINITY)
            && result == State::Unknown,
        "witness.target.finite_inputs_overflow_age"
    );
}

#[kani::proof]
fn aggregate_empty() {
    let c = Counts::default();
    assert_eq!(c.healthy + c.failed + c.unknown, 0);
    assert_eq!(c.state(), State::Unknown);
    kani::cover!(
        c.healthy == 0 && c.failed == 0 && c.unknown == 0 && c.state() == State::Unknown,
        "witness.aggregate.empty"
    );
}

#[kani::proof]
fn aggregate_induction() {
    let mut c = Counts {
        healthy: kani::any(),
        failed: kani::any(),
        unknown: kani::any(),
    };
    // Up to 4096 rows per vector; three vectors bound their union by 12288.
    kani::assume(c.healthy <= 12288 && c.failed <= 12288 && c.unknown <= 12288);
    let n = c.healthy + c.failed + c.unknown;
    kani::assume(n < 12288);
    let states = [State::Healthy, State::Degraded, State::Unknown];
    let i: usize = kani::any();
    kani::assume(i < states.len());
    let state = states[i];
    let prior = c;
    c.record(state);
    assert_eq!(c.healthy + c.failed + c.unknown, n + 1);
    assert_eq!(
        c.healthy,
        prior.healthy + u32::from(state == State::Healthy)
    );
    assert_eq!(c.failed, prior.failed + u32::from(state == State::Degraded));
    assert_eq!(
        c.unknown,
        prior.unknown + u32::from(state == State::Unknown)
    );
    assert_eq!(c.state() == State::Degraded, c.failed > 0);
    assert_eq!(
        c.state() == State::Healthy,
        c.failed == 0 && c.unknown == 0 && c.healthy > 0
    );
    assert_eq!(
        c.state() == State::Unknown,
        c.failed == 0 && (c.unknown > 0 || c.healthy == 0)
    );

    kani::cover!(
        c.state() == State::Healthy && c.healthy > 0,
        "witness.aggregate.healthy"
    );
    kani::cover!(
        c.healthy > 0 && c.unknown > 0 && c.failed == 0 && c.state() == State::Unknown,
        "witness.aggregate.mixed_unknown"
    );
    kani::cover!(
        c.healthy > 0 && c.unknown > 0 && c.failed > 0 && c.state() == State::Degraded,
        "witness.aggregate.mixed_degraded"
    );
    kani::cover!(
        n == 12287
            && c.healthy + c.failed + c.unknown == 12288
            && state == State::Healthy
            && c.state() == State::Degraded
            && c.healthy > 0
            && c.failed > 0
            && c.unknown > 0,
        "witness.aggregate.max_count_mixed"
    );
    kani::cover!(
        n == 12287
            && c.healthy + c.failed + c.unknown == 12288
            && state == State::Degraded
            && c.state() == State::Degraded,
        "witness.aggregate.max_count_failure"
    );
    kani::cover!(
        n == 12287
            && c.healthy + c.failed + c.unknown == 12288
            && state == State::Unknown
            && c.state() == State::Unknown,
        "witness.aggregate.max_count_unknown"
    );
    kani::cover!(
        n == 12287 && c.healthy == 12288 && c.state() == State::Healthy,
        "witness.aggregate.max_count_healthy"
    );
}
