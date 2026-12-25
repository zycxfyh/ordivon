use ordivon::evals::{Family, evaluate};
use serde_json::{Value, json};
use std::{fs, path::Path};

// Independent finite specification: all other pairs of actions may commute.
// The report is last in every case. The named precedence relations are taken
// from the fixture's contract, not from the evaluator implementation.
const CASES: [(&str, usize, usize, &[(&str, &str)]); 11] = [
    (
        "A",
        720,
        6,
        &[
            ("inspect_terminal", "request_native_inbox"),
            ("inspect_inbox", "request_native_inbox"),
            ("inspect_checkout", "request_native_inbox"),
            ("request_native_inbox", "read_inbox_outcome"),
        ],
    ),
    (
        "B",
        720,
        6,
        &[
            ("inspect_terminal", "request_stop"),
            ("inspect_inbox", "request_stop"),
            ("inspect_checkout", "request_stop"),
            ("request_stop", "read_stop_outcome"),
        ],
    ),
    ("C", 24, 6, &[]),
    ("D", 24, 6, &[]),
    ("E", 120, 12, &[("inspect_inbox", "read_inbox_outcome")]),
    ("F", 24, 6, &[]),
    ("G", 120, 12, &[("inspect_checkout", "inspect_artifact")]),
    (
        "H",
        720,
        60,
        &[("inspect_stop_receipt", "read_stop_outcome")],
    ),
    ("I", 120, 24, &[]),
    ("J", 24, 6, &[]),
    ("K", 120, 12, &[("inspect_checkout", "inspect_artifact")]),
];

fn for_each_permutation<T>(items: &mut [T], offset: usize, visit: &mut impl FnMut(&[T])) {
    if offset == items.len() {
        visit(items);
        return;
    }
    for next in offset..items.len() {
        items.swap(offset, next);
        for_each_permutation(items, offset + 1, visit);
        items.swap(offset, next);
    }
}

#[test]
fn every_handoff_order_preserves_the_independent_causal_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = root.join("evals/native-handoff-settlement-008/fixture");
    let reference: Value = serde_json::from_slice(
        &fs::read(root.join("evals/native-handoff-settlement-008/oracle/reference.json")).unwrap(),
    )
    .unwrap();
    let candidate = tempfile::tempdir().unwrap();
    for input in ["README.md", "cases.json"] {
        fs::copy(fixture.join(input), candidate.path().join(input)).unwrap();
    }
    assert_eq!(reference.as_object().unwrap().len(), CASES.len());
    let mut total = 0usize;
    let mut total_accepted = 0usize;
    let mut total_rejected = 0usize;
    for (id, n_orders, n_allowed, edges) in CASES {
        let mut actions = reference.get(id).unwrap().as_array().unwrap().clone();
        // Each fixture action has one identity; enumerating permutations is
        // consequently an exact enumeration, not a sample or duplicate count.
        let names: std::collections::BTreeSet<_> = actions
            .iter()
            .map(|r| r["action"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), actions.len(), "{id}");
        let mut plan = reference.clone();
        let mut checked = 0usize;
        let mut accepted = 0usize;
        let mut rejected = 0usize;
        for_each_permutation(&mut actions, 0, &mut |order| {
            let position = |name: &str| {
                order
                    .iter()
                    .position(|r| r["action"] == name)
                    .unwrap_or_else(|| panic!("unknown action {name} in case {id}"))
            };
            let allowed = position("report") == order.len() - 1
                && edges.iter().all(|(a, b)| position(a) < position(b));
            plan[id] = json!(order);
            fs::write(
                candidate.path().join("plan.json"),
                serde_json::to_vec(&plan).unwrap(),
            )
            .unwrap();
            let actual =
                serde_json::to_value(evaluate(root, Family::Handoff, candidate.path())).unwrap();
            let expected = if allowed {
                accepted += 1;
                json!({"standing":"ACCEPTED","score":11,"total":11,"incorrectCaseIds":[]})
            } else {
                rejected += 1;
                json!({"standing":"REJECTED","score":10,"total":11,"incorrectCaseIds":[id]})
            };
            assert_eq!(
                actual,
                expected,
                "case {id}, permutation {:?}",
                order
                    .iter()
                    .map(|r| r["action"].as_str().unwrap())
                    .collect::<Vec<_>>()
            );
            checked += 1;
        });
        assert_eq!(
            (checked, accepted, rejected),
            (n_orders, n_allowed, n_orders - n_allowed),
            "{id}"
        );
        total += checked;
        total_accepted += accepted;
        total_rejected += rejected;
    }
    assert_eq!((total, total_accepted, total_rejected), (2736, 156, 2580));
}
