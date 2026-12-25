//! Exhaustive finite representatives through the real label join and classifier.
use ordivon::network::{Sample, Scope, State, classify};
use serde_json::json;

#[test]
fn cartesian_partition_and_label_join_commute_with_permutation() {
    let at = 1000.0;
    let binary = [None, Some("0"), Some("1")];
    // Explicit representative equivalence classes: missing, stale, boundary,
    // inside window, current, future. Inclusion is the source-domain contract,
    // not calculated by the target function under test.
    let time = [
        (None, false),
        (Some("699.9999"), false),
        (Some("700"), true),
        (Some("700.0001"), true),
        (Some("999"), true),
        (Some("1000"), true),
        (Some("1000.0001"), false),
    ];
    let mut regimes = Vec::new();
    for up in binary {
        for probe in binary {
            for (ts, fresh) in time {
                let expected = match (up, probe, ts, fresh) {
                    (None, None, None, _) => None,
                    (Some("1"), Some("1"), Some(_), true) => Some(0),
                    (Some("1"), Some("0"), Some(_), true) => Some(1),
                    _ => Some(2),
                };
                regimes.push(([up, probe, ts], expected));
            }
        }
    }
    for scope in [Scope::Windows, Scope::Wsl] {
        let lane = if scope == Scope::Windows {
            "windows"
        } else {
            ""
        };
        for (first, first_outcome) in &regimes {
            for (second, second_outcome) in &regimes {
                let mut expected = [0; 3];
                for &class in [first_outcome, second_outcome].into_iter().flatten() {
                    expected[class] += 1;
                }
                let state = if expected[1] > 0 {
                    State::Degraded
                } else if expected[2] > 0 || expected[0] == 0 {
                    State::Unknown
                } else {
                    State::Healthy
                };
                for reverse_and_rename in [false, true] {
                    let mut rows: [Vec<Sample>; 3] = std::array::from_fn(|_| Vec::new());
                    for (key, values) in [("a", first), ("b", second)] {
                        for (i, raw) in values.iter().enumerate() {
                            if let Some(raw) = raw {
                                rows[i].push(serde_json::from_value(json!({
                                "metric":{
                                    // Same instance and job; only other tag differs.
                                    "job":"blackbox-unit","instance":"shared","lane":lane,"target":key,
                                    "__name__":if reverse_and_rename {"renamed"}else{["up","probe_success","timestamp"][i]}
                                },
                                "value":[at,raw]
                            })).unwrap());
                            }
                        }
                    }
                    if reverse_and_rename {
                        for rs in &mut rows {
                            rs.reverse();
                        }
                    }
                    let [u, p, t] = rows;
                    let got = classify(scope, at, u, p, t).unwrap();
                    assert_eq!(
                        [got.counts.healthy, got.counts.failed, got.counts.unknown],
                        expected
                    );
                    assert_eq!(got.state, state);
                }
            }
        }
    }
}
