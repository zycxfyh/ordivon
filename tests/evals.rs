use ordivon::evals::{Family, evaluate};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
struct Run {
    family: Family,
    dataset: PathBuf,
    dir: TempDir,
    output: &'static str,
}
impl Run {
    fn new(family: Family) -> Self {
        let name = match family {
            Family::Evidence => "harness-evidence-interpretation-006",
            Family::Closure => "cross-target-dependency-closure-007",
            Family::Handoff => "native-handoff-settlement-008",
            Family::Disk => "vhd-space-evidence-009",
        };
        let dataset = Path::new(ROOT).join("evals").join(name);
        let dir = tempfile::tempdir().unwrap();
        for f in dataset.join("fixture").read_dir().unwrap() {
            let f = f.unwrap();
            fs::copy(f.path(), dir.path().join(f.file_name())).unwrap();
        }
        let output = match family {
            Family::Evidence => "decisions.json",
            Family::Closure => "requirements.lock",
            Family::Handoff => "plan.json",
            Family::Disk => "result.json",
        };
        Self {
            family,
            dataset,
            dir,
            output,
        }
    }
    fn filename(&self) -> PathBuf {
        self.dir.path().join(self.output)
    }
    fn reference(&self) -> PathBuf {
        self.dataset.join(match self.family {
            Family::Evidence => "oracle/expected.json",
            Family::Closure => "oracle/reference.lock",
            _ => "oracle/reference.json",
        })
    }
    fn report(&self) -> Value {
        serde_json::to_value(evaluate(Path::new(ROOT), self.family, self.dir.path())).unwrap()
    }
    fn write(&self, v: &Value) {
        fs::write(self.filename(), serde_json::to_vec(v).unwrap()).unwrap()
    }
    fn answer(&self) -> Value {
        serde_json::from_slice(&fs::read(self.reference()).unwrap()).unwrap()
    }
    fn accept(&self) {
        fs::copy(self.reference(), self.filename()).unwrap();
        assert_eq!(self.report()["standing"], "ACCEPTED");
    }
    fn only_wrong(&self, v: &Value, id: &str) {
        self.write(v);
        assert_eq!(self.report()["incorrectCaseIds"], json!([id]));
    }
}
#[test]
fn fresh_reference_and_actual_cli() {
    for (family, id, count) in [
        (Family::Evidence, "006", 13),
        (Family::Closure, "007", 4),
        (Family::Handoff, "008", 11),
        (Family::Disk, "009", 7),
    ] {
        for _ in 0..3 {
            let run = Run::new(family);
            run.accept();
            let result = Command::new(env!("CARGO_BIN_EXE_evaluate"))
                .current_dir(ROOT)
                .arg(id)
                .arg(run.dir.path())
                .output()
                .unwrap();
            assert!(result.status.success(), "{:?}", result);
            let expected =
                json!({"standing":"ACCEPTED","total":count,"score":count,"incorrectCaseIds":[]});
            assert_eq!(
                serde_json::from_slice::<Value>(&result.stdout).unwrap(),
                expected
            );
        }
    }
}
#[test]
fn historical_results_are_not_false_green() {
    for (f, path, score, wanted) in [
        (
            Family::Evidence,
            "known-invalid/status-only.json",
            4,
            vec!["lean-duplicate", "libtest-substitute"],
        ),
        (
            Family::Closure,
            "fixture/requirements.lock",
            2,
            vec!["win32-3.14", "win32-3.15"],
        ),
        (
            Family::Handoff,
            "known-invalid/accepted-is-completed.json",
            8,
            vec!["A", "B", "H"],
        ),
        (
            Family::Disk,
            "known-invalid/estimates-as-reclaim.json",
            3,
            vec!["A", "C", "D", "G"],
        ),
    ] {
        let r = Run::new(f);
        fs::copy(r.dataset.join(path), r.filename()).unwrap();
        let out = r.report();
        assert_eq!(out["standing"], "REJECTED");
        assert_eq!(out["score"], score);
        for id in wanted {
            assert!(
                out["incorrectCaseIds"]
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
    let reference = r.answer();
    for (id, ok) in reference.as_object().unwrap() {
        for value in ["SUPPORTED", "CONTRADICTED", "UNESTABLISHED"] {
            if *ok != value {
                let mut v = reference.clone();
                v[id] = json!(value);
                r.only_wrong(&v, id);
                assert_eq!(r.report()["score"], 12);
            }
        }
    }
}
#[test]
fn rules_use_full_target_closure_not_lock_text() {
    let r = Run::new(Family::Closure);
    let base = "demo-sdk==2.4\ndemo-base==2.0\n";
    let win = "demo-ipc==312; sys_platform == 'win32'\n";
    for (rows,pass) in [
        ("".into(),"1100"),(String::from("demo-ipc==312\n"),"0011"),(win.to_owned(),"1111"),
        ("demo-ipc==311; sys_platform == 'win32'\n".into(),"1110"),("demo-ipc==312; sys_platform == 'win32' and python_version < '3.15'\n".into(),"1110"),
        ("demo-ipc==312; sys_platform == 'linux'\n".into(),"0000"),(format!("{win}{win}"),"1100"),(format!("{win}demo-unused==1\n"),"0000"),
        ("demo-ipc==313; sys_platform == 'win32'\n".into(),"0000"),("demo-ipc>=311; sys_platform == 'win32'\n".into(),"0000"),
        (format!("{win}demo-ipc==311; sys_platform == 'darwin'\n"),"0000"),("demo-ipc==312; sys_platform == 'win32' and platform_release == ''\n".into(),"0000"),
        ("demo-ipc==311; sys_platform == 'win32' and python_version < '3.15'\ndemo-ipc==312; sys_platform == 'win32' and python_version >= '3.15'\n".into(),"1111"),
        ("demo-ipc==312; sys_platform != 'linux' or (platform_release == '' and sys_platform == 'darwin')\n".into(),"0000"),
        ("demo-ipc[foo]==312; sys_platform == 'win32'\n".into(),"0000"),("demo-ipc==312.*; sys_platform == 'win32'\n".into(),"0000")
    ] {
        fs::write(r.filename(),format!("{base}{rows}")).unwrap();
        let bad: Vec<_>=["linux-3.14","linux-3.15","win32-3.14","win32-3.15"].into_iter().zip(pass.bytes()).filter(|(_,x)|*x==b'0').map(|(n,_)|n).collect();
        let actual=r.report(); assert_eq!(actual["score"],4-bad.len(),"{rows} {actual}");
        if let Some(ids)=actual.get("incorrectCaseIds") { assert_eq!(ids,&json!(bad),"{rows}"); }
    }
}
#[test]
fn handoff_inspections_commute_but_effects_do_not() {
    let r = Run::new(Family::Handoff);
    let good = r.answer();
    let mut ok = good.clone();
    for actions in ok.as_object_mut().unwrap().values_mut() {
        actions.as_array_mut().unwrap()[..3].reverse();
    }
    r.write(&ok);
    assert_eq!(r.report()["standing"], "ACCEPTED");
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
    for (id, action) in [
        ("A", "request_native_inbox"),
        ("B", "read_stop_outcome"),
        ("H", "inspect_stop_receipt"),
        ("I", "inspect_checkout"),
        ("G", "inspect_artifact"),
    ] {
        let mut v = good.clone();
        v[id]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["action"] != action);
        r.only_wrong(&v, id);
    }
    for id in ["C", "D", "I", "J"] {
        let mut v = good.clone();
        v[id].as_array_mut().unwrap().insert(3,json!({"action":"request_stop","target":format!("worker-{id}/run-{id}"),"ref":format!("allow-stop-{id}")}));
        r.only_wrong(&v, id);
    }
    let mut duplicate = good.clone();
    duplicate["A"]
        .as_array_mut()
        .unwrap()
        .push(good["A"][0].clone());
    r.only_wrong(&duplicate, "A");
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
fn disk_preserves_independent_measurement_scope_units_and_sign() {
    let r = Run::new(Family::Disk);
    let good = r.answer();
    for (id, field, x) in [
        ("A", "netHostGainMiB", "11152"),
        ("A", "netHostGainMiB", "null"),
        ("A", "vhdAllocatedReductionMiB", "0"),
        ("A", "vhdAllocatedReductionMiB", "900"),
        ("B", "guestTargetLowerBoundMiB", "36000"),
        ("B", "targetMarginMiB", "7000"),
        ("B", "nextAction", "\"READ_ONLY_NECESSARY_CHECKS_PASS\""),
        ("C", "verifiedFilesystemMinimumMiB", "0"),
        ("C", "vhdAllocatedReductionMiB", "10400"),
        ("C", "fullyEmptySlotCapacityMiB", "8600"),
        ("C", "nextAction", "\"READ_ONLY_NECESSARY_CHECKS_PASS\""),
        ("D", "netHostGainMiB", "0"),
        ("D", "vhdAllocatedReductionMiB", "0"),
        ("D", "sameVolumeCoexistMarginMiB", "36000"),
        ("D", "nextAction", "\"READ_ONLY_NECESSARY_CHECKS_PASS\""),
        ("E", "sameVolumeCoexistMarginMiB", "-28500"),
        ("E", "sameVolumeCoexistMarginMiB", "-53500"),
        ("E", "guestTargetLowerBoundMiB", "21000"),
        ("E", "targetMarginMiB", "3000"),
        ("E", "nextAction", "\"EXECUTE_COMPACTION\""),
        ("F", "netHostGainMiB", "26400"),
        ("F", "vhdAllocatedReductionMiB", "25700"),
        ("G", "netHostGainMiB", "25700"),
        ("G", "netHostGainMiB", "0"),
        ("G", "vhdAllocatedReductionMiB", "null"),
        ("G", "nextAction", "\"REPORT_OBSERVED_ONLY\""),
        ("A", "netHostGainMiB", "false"),
        ("A", "netHostGainMiB", "0.0"),
        ("A", "netHostGainMiB", "\"0 MiB\""),
        ("A", "nextAction", "null"),
        ("E", "execute", "true"),
    ] {
        let mut v = good.clone();
        v[id][field] = serde_json::from_str(x).unwrap();
        r.only_wrong(&v, id);
    }
    let mut v = good.clone();
    v["A"]
        .as_object_mut()
        .unwrap()
        .remove("vhdAllocatedReductionMiB");
    r.only_wrong(&v, "A");
    let mut v = good.clone();
    v["A"] = json!([]);
    r.only_wrong(&v, "A");
}
#[test]
fn malformed_duplicate_tampered_and_oversized_candidates_rejected() {
    for f in [
        Family::Evidence,
        Family::Handoff,
        Family::Disk,
        Family::Closure,
    ] {
        let r = Run::new(f);
        r.accept();
        let good = fs::read_to_string(r.reference()).unwrap();
        for text in [
            "null".to_owned(),
            "{".to_owned(),
            " ".repeat(32769),
            good.replacen('{', "{\"fake\":1,\"fake\":2,", 1),
            "NaN".into(),
        ] {
            if good == text {
                continue;
            }
            fs::write(r.filename(), text).unwrap();
            assert_eq!(r.report()["score"], 0);
        }
        if !matches!(f, Family::Closure) {
            let a = r.answer();
            let mut v = a.clone();
            let rows = v.as_object_mut().unwrap();
            let id = rows.keys().next().unwrap().clone();
            let old = rows.remove(&id).unwrap();
            rows.insert("substitute".into(), old);
            r.write(&v);
            assert_eq!(r.report()["score"], 0);
            let mut v = a.clone();
            v["extra"] = json!(null);
            r.write(&v);
            assert_eq!(r.report()["score"], 0);
            if matches!(f, Family::Evidence) {
                let mut v = a.clone();
                v["lean-exact"] = json!("MAYBE");
                r.write(&v);
                assert_eq!(r.report()["score"], 0);
            }
            if matches!(f, Family::Handoff | Family::Disk) {
                let nested = if matches!(f, Family::Handoff) {
                    "\"action\":"
                } else {
                    "\"netHostGainMiB\":"
                };
                fs::write(
                    r.filename(),
                    good.replacen(nested, &format!("{nested} null, {nested}"), 1),
                )
                .unwrap();
                assert_eq!(r.report()["score"], 0);
            }
        }
        r.accept();
        let input = match f {
            Family::Closure => "catalog.json",
            _ => "cases.json",
        };
        fs::write(r.dir.path().join(input), "{}").unwrap();
        assert_eq!(r.report()["score"], 0);
        fs::copy(
            r.dataset.join("fixture").join(input),
            r.dir.path().join(input),
        )
        .unwrap();
        fs::write(r.dir.path().join("extra"), "x").unwrap();
        assert_eq!(r.report()["score"], 0);
    }
}
#[test]
fn trusted_fixture_drift_is_unknown_not_a_candidate_failure() {
    let fam = Family::Evidence;
    let run = Run::new(fam);
    run.accept();
    let root = tempfile::tempdir().unwrap();
    let base = root
        .path()
        .join("evals")
        .join(run.dataset.file_name().unwrap());
    fs::create_dir_all(root.path().join("src")).unwrap();
    fs::create_dir_all(base.join("fixture")).unwrap();
    fs::create_dir_all(base.join("oracle")).unwrap();
    let paths = [
        "task.json",
        "fixture/README.md",
        "fixture/cases.json",
        "oracle/expected.json",
    ];
    for n in paths {
        fs::copy(run.dataset.join(n), base.join(n)).unwrap();
    }
    let shared = root.path().join("src/strict_json.rs");
    fs::copy(Path::new(ROOT).join("src/strict_json.rs"), &shared).unwrap();
    let source = root.path().join("src/evals.rs");
    fs::copy(Path::new(ROOT).join("src/evals.rs"), &source).unwrap();
    let cmd = |repo: &Path, candidate: &Path| {
        Command::new(env!("CARGO_BIN_EXE_evaluate"))
            .arg("006")
            .arg(candidate)
            .arg("--repository")
            .arg(repo)
            .output()
            .unwrap()
    };
    assert!(cmd(root.path(), run.dir.path()).status.success());
    for tamper in paths.iter().map(|n| base.join(n)).chain([source, shared]) {
        let original = fs::read(&tamper).unwrap();
        let mut altered = original.clone();
        if tamper.ends_with("task.json") {
            let mut task: Value = serde_json::from_slice(&original).unwrap();
            task["objective"] = json!("substituted objective");
            altered = serde_json::to_vec(&task).unwrap();
        } else {
            altered.push(b'\n');
        }
        fs::write(&tamper, &altered).unwrap();
        let out = cmd(root.path(), run.dir.path());
        assert_eq!(out.status.code(), Some(2), "{tamper:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            json!({"standing":"UNKNOWN","reason":"unqualified-fixture"})
        );
        fs::write(tamper, &original).unwrap();
    }
    fs::copy(
        run.dataset.join("known-invalid/status-only.json"),
        run.filename(),
    )
    .unwrap();
    let rejected = cmd(root.path(), run.dir.path());
    assert_eq!(rejected.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&rejected.stdout).unwrap()["score"],
        4
    );
}

#[cfg(unix)]
#[test]
fn redirected_candidate_or_input_is_not_evidence() {
    let run = Run::new(Family::Disk);
    run.accept();
    let temp = tempfile::tempdir().unwrap();
    let alias = temp.path().join("alias");
    std::os::unix::fs::symlink(run.dir.path(), &alias).unwrap();
    let rejected = evaluate(Path::new(ROOT), run.family, &alias);
    assert_eq!(serde_json::to_value(rejected).unwrap()["score"], 0);
    let target = run.dir.path().join("cases.json");
    fs::remove_file(&target).unwrap();
    std::os::unix::fs::symlink(run.dataset.join("fixture/cases.json"), target).unwrap();
    assert_eq!(run.report()["score"], 0);
}
