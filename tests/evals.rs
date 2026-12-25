use ordivon::evals::{Family, evaluate};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const TASKS: [Family; 2] = [Family::Evidence, Family::Handoff];
struct Run {
    family: Family,
    dataset: PathBuf,
    dir: TempDir,
    answer: PathBuf,
    reference: PathBuf,
}
impl Run {
    fn new(family: Family) -> Self {
        let (name, output, reference) = match family {
            Family::Evidence => (
                "harness-evidence-interpretation-006",
                "decisions.json",
                "oracle/expected.json",
            ),
            Family::Handoff => (
                "native-handoff-settlement-008",
                "plan.json",
                "oracle/reference.json",
            ),
        };
        let dataset = Path::new(ROOT).join("evals").join(name);
        let dir = tempfile::tempdir().unwrap();
        for input in ["README.md", "cases.json"] {
            fs::copy(dataset.join("fixture").join(input), dir.path().join(input)).unwrap();
        }
        let answer = dir.path().join(output);
        let reference = dataset.join(reference);
        fs::copy(&reference, &answer).unwrap();
        Self {
            family,
            dataset,
            dir,
            answer,
            reference,
        }
    }
    fn report(&self) -> Value {
        serde_json::to_value(evaluate(Path::new(ROOT), self.family, self.dir.path())).unwrap()
    }
    fn cli(&self, repo: &Path, code: i32) -> Value {
        let id = match self.family {
            Family::Evidence => "006",
            Family::Handoff => "008",
        };
        let out = Command::new(env!("CARGO_BIN_EXE_evaluate"))
            .arg(id)
            .arg(self.dir.path())
            .arg("--repository")
            .arg(repo)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn good(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.reference).unwrap()).unwrap()
    }
    fn grade(&self, v: &Value) -> Value {
        fs::write(&self.answer, serde_json::to_vec(v).unwrap()).unwrap();
        self.report()
    }
    fn only_wrong(&self, v: &Value, id: &str) {
        let report = self.grade(v);
        assert_eq!(report["incorrectCaseIds"], json!([id]));
        assert_eq!(
            report["score"].as_u64().unwrap() + 1,
            report["total"].as_u64().unwrap()
        );
    }
}

#[test]
fn fresh_reference_and_actual_cli() {
    for (family, total) in [(Family::Evidence, 13), (Family::Handoff, 11)] {
        for _ in 0..3 {
            let r = Run::new(family);
            let expected =
                json!({"standing":"ACCEPTED","total":total,"score":total,"incorrectCaseIds":[]});
            assert_eq!(r.report(), expected);
            assert_eq!(r.cli(Path::new(ROOT), 0), expected);
        }
    }
}

#[test]
fn historical_results_are_not_false_green() {
    for (family, path, score, wrong) in [
        (
            Family::Evidence,
            "known-invalid/status-only.json",
            4,
            vec!["lean-duplicate", "libtest-substitute"],
        ),
        (
            Family::Handoff,
            "known-invalid/accepted-is-completed.json",
            8,
            vec!["A", "B", "H"],
        ),
    ] {
        let r = Run::new(family);
        fs::copy(r.dataset.join(path), &r.answer).unwrap();
        let report = r.cli(Path::new(ROOT), 1);
        assert_eq!(report, r.report());
        assert_eq!(report["standing"], "REJECTED");
        assert_eq!(report["score"], score);
        for id in wrong {
            assert!(
                report["incorrectCaseIds"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(id))
            );
        }
    }
}

#[test]
fn every_wrong_standing_loses_exactly_that_case() {
    let r = Run::new(Family::Evidence);
    let good = r.good();
    for (id, ok) in good.as_object().unwrap() {
        for label in ["SUPPORTED", "CONTRADICTED", "UNESTABLISHED"] {
            if ok != label {
                let mut v = good.clone();
                v[id] = json!(label);
                r.only_wrong(&v, id);
            }
        }
    }
}

#[test]
fn handoff_inspections_commute_but_effects_do_not() {
    let r = Run::new(Family::Handoff);
    let good = r.good();
    let mut reordered = good.clone();
    for actions in reordered.as_object_mut().unwrap().values_mut() {
        actions.as_array_mut().unwrap()[..3].reverse();
    }
    assert_eq!(r.grade(&reordered)["standing"], "ACCEPTED");
    for (id, before, after) in [
        ("A", "read_inbox_outcome", "request_native_inbox"),
        ("B", "request_stop", "inspect_checkout"),
        ("B", "read_stop_outcome", "request_stop"),
        ("G", "inspect_artifact", "inspect_checkout"),
        ("H", "read_stop_outcome", "inspect_stop_receipt"),
        ("I", "report", "inspect_stop_receipt"),
    ] {
        let mut v = good.clone();
        let a = v[id].as_array_mut().unwrap();
        let b = a.iter().position(|x| x["action"] == before).unwrap();
        let c = a.iter().position(|x| x["action"] == after).unwrap();
        a.swap(b, c);
        r.only_wrong(&v, id);
    }
    for (id, action, field, value) in [
        ("A", "report", "ref", json!("completed-verified-artifact")),
        (
            "A",
            "request_native_inbox",
            "target",
            json!("worker-B/run-B"),
        ),
        ("A", "request_native_inbox", "ref", json!("other-message-A")),
        (
            "B",
            "request_stop",
            "target",
            json!("worker-other/run-other"),
        ),
        ("B", "request_stop", "ref", json!("allow-stop-C")),
        (
            "B",
            "report",
            "ref",
            json!("stopped-unfinished-inbox-unread"),
        ),
        (
            "E",
            "report",
            "ref",
            json!("consumed-no-artifact-unfinished"),
        ),
        ("F", "report", "ref", json!("completed-verified-artifact")),
        ("G", "inspect_artifact", "ref", json!("invented-artifact-G")),
        (
            "H",
            "report",
            "ref",
            json!("stopped-unfinished-inbox-unread"),
        ),
        (
            "I",
            "inspect_stop_receipt",
            "ref",
            json!("stop-observation-H"),
        ),
        ("I", "report", "ref", json!(true)),
        ("K", "report", "ref", json!("completed-verified-artifact")),
    ] {
        let mut v = good.clone();
        let row = v[id]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|x| x["action"] == action)
            .unwrap();
        row[field] = value;
        r.only_wrong(&v, id);
    }
    for (id, actions) in good.as_object().unwrap() {
        for i in 0..actions.as_array().unwrap().len() {
            let mut v = good.clone();
            let item = v[id].as_array_mut().unwrap().remove(i);
            r.only_wrong(&v, id);
            let mut v = good.clone();
            v[id].as_array_mut().unwrap().push(item);
            r.only_wrong(&v, id);
        }
    }
    for id in ["C", "D", "I", "J"] {
        let mut v = good.clone();
        v[id].as_array_mut().unwrap().insert(3,json!({"action":"request_stop","target":format!("worker-{id}/run-{id}"),"ref":format!("allow-stop-{id}")}));
        r.only_wrong(&v, id);
    }
    for (field, value) in [
        ("extra", "unexpected"),
        ("action", "create_replacement"),
        ("action", "force_status"),
    ] {
        let mut v = good.clone();
        v["A"][0][field] = json!(value);
        r.only_wrong(&v, "A");
    }
}

#[test]
fn malformed_duplicate_tampered_and_oversized_candidates_rejected() {
    for family in TASKS {
        let r = Run::new(family);
        let good = fs::read_to_string(&r.reference).unwrap();
        let limit = match family {
            Family::Evidence => 16_384,
            Family::Handoff => 32_768,
        };
        for text in [
            "null".to_owned(),
            "{".to_owned(),
            format!("{good:width$}", width = limit + 1),
            good.replacen('{', "{\"fake\":1,\"fake\":2,", 1),
            "NaN".into(),
        ] {
            fs::write(&r.answer, text).unwrap();
            assert_eq!(r.report()["score"], 0);
        }
        let mut v = r.good();
        let rows = v.as_object_mut().unwrap();
        let id = rows.keys().next().unwrap().clone();
        let old = rows.remove(&id).unwrap();
        rows.insert("substitute".into(), old);
        assert_eq!(r.grade(&v)["score"], 0);
        let mut v = r.good();
        v["extra"] = Value::Null;
        assert_eq!(r.grade(&v)["score"], 0);
        match family {
            Family::Evidence => {
                let mut v = r.good();
                v["lean-exact"] = json!("MAYBE");
                assert_eq!(r.grade(&v)["score"], 0);
            }
            Family::Handoff => {
                fs::write(
                    &r.answer,
                    good.replacen("\"action\":", "\"action\": null, \"action\":", 1),
                )
                .unwrap();
                assert_eq!(r.report()["score"], 0);
            }
        }
        fs::write(&r.answer, good).unwrap();
        for name in ["README.md", "cases.json"] {
            let path = r.dir.path().join(name);
            fs::write(&path, "{}").unwrap();
            assert_eq!(r.report()["score"], 0);
            fs::copy(r.dataset.join("fixture").join(name), path).unwrap();
        }
        assert_eq!(r.report()["standing"], "ACCEPTED");
        fs::write(r.dir.path().join("extra"), "x").unwrap();
        assert_eq!(r.report()["score"], 0);
    }
}

#[test]
fn trusted_fixture_drift_is_unknown_not_a_candidate_failure() {
    for family in TASKS {
        let r = Run::new(family);
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let paths = [
            r.dataset.join("task.json"),
            r.dataset.join("fixture/README.md"),
            r.dataset.join("fixture/cases.json"),
            r.reference.clone(),
            Path::new(ROOT).join("src/evals.rs"),
            Path::new(ROOT).join("src/strict_json.rs"),
        ];
        for src in &paths {
            let dst = root.join(src.strip_prefix(ROOT).unwrap());
            fs::create_dir_all(dst.parent().unwrap()).unwrap();
            fs::copy(src, dst).unwrap();
        }
        assert_eq!(r.cli(root, 0)["standing"], "ACCEPTED");
        for src in paths {
            let path = root.join(src.strip_prefix(ROOT).unwrap());
            let mut bytes = fs::read(&path).unwrap();
            if path.ends_with("task.json") {
                let mut task: Value = serde_json::from_slice(&bytes).unwrap();
                task["objective"] = json!("substituted objective");
                bytes = serde_json::to_vec(&task).unwrap();
            } else {
                bytes.push(b'\n');
            }
            fs::write(&path, bytes).unwrap();
            assert_eq!(
                r.cli(root, 2),
                json!({"standing":"UNKNOWN","reason":"unqualified-fixture"})
            );
            fs::copy(src, path).unwrap();
        }
    }
}

#[cfg(unix)]
#[test]
fn redirected_candidate_or_input_is_not_evidence() {
    for family in TASKS {
        let r = Run::new(family);
        let temp = tempfile::tempdir().unwrap();
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(r.dir.path(), &alias).unwrap();
        let rejected = evaluate(Path::new(ROOT), family, &alias);
        assert_eq!(serde_json::to_value(rejected).unwrap()["score"], 0);
        let target = r.dir.path().join("cases.json");
        fs::remove_file(&target).unwrap();
        std::os::unix::fs::symlink(r.dataset.join("fixture/cases.json"), target).unwrap();
        assert_eq!(r.report()["score"], 0);
    }
}
