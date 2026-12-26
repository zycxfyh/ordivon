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
    fn grade(&self, v: &Value) -> Value {
        self.write(v);
        self.report()
    }
    fn cli(&self, repo: &Path, code: i32) -> Value {
        let id = match self.family {
            Family::Evidence => "006",
            Family::Closure => "007",
            Family::Handoff => "008",
            Family::Disk => "009",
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
    fn only_wrong(&self, v: &Value, id: &str) {
        self.write(v);
        let report = self.report();
        assert_eq!(report["incorrectCaseIds"], json!([id]));
        assert_eq!(
            report["score"].as_u64().unwrap() + 1,
            report["total"].as_u64().unwrap()
        );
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
        let out = r.cli(Path::new(ROOT), 1);
        assert_eq!(out, r.report());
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
            " ".repeat(match f {
                Family::Evidence => 16385,
                Family::Closure => 8193,
                _ => 32769,
            }),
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
        for input in r.dataset.join("fixture").read_dir().unwrap() {
            let input = input.unwrap();
            let target = r.dir.path().join(input.file_name());
            if target == r.filename() {
                continue;
            }
            fs::write(&target, "{}").unwrap();
            assert_eq!(r.report()["score"], 0);
            fs::copy(input.path(), target).unwrap();
        }
        assert_eq!(r.report()["standing"], "ACCEPTED");
        fs::write(r.dir.path().join("extra"), "x").unwrap();
        assert_eq!(r.report()["score"], 0);
    }
}
#[test]
fn trusted_fixture_drift_is_unknown_not_a_candidate_failure() {
    for family in [
        Family::Evidence,
        Family::Closure,
        Family::Handoff,
        Family::Disk,
    ] {
        let r = Run::new(family);
        r.accept();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut paths = vec![
            r.dataset.join("task.json"),
            r.reference(),
            Path::new(ROOT).join("src/evals.rs"),
            Path::new(ROOT).join("src/strict_json.rs"),
        ];
        paths.extend(
            r.dataset
                .join("fixture")
                .read_dir()
                .unwrap()
                .map(|e| e.unwrap().path()),
        );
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
        let bad = match family {
            Family::Evidence => "known-invalid/status-only.json",
            Family::Closure => "fixture/requirements.lock",
            Family::Handoff => "known-invalid/accepted-is-completed.json",
            Family::Disk => "known-invalid/estimates-as-reclaim.json",
        };
        fs::copy(r.dataset.join(bad), r.filename()).unwrap();
        assert_eq!(r.cli(root, 1)["standing"], "REJECTED");
    }
}

#[cfg(unix)]
#[test]
fn redirected_candidate_or_input_is_not_evidence() {
    for family in [
        Family::Evidence,
        Family::Closure,
        Family::Handoff,
        Family::Disk,
    ] {
        let r = Run::new(family);
        r.accept();
        let temp = tempfile::tempdir().unwrap();
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(r.dir.path(), &alias).unwrap();
        assert_eq!(
            serde_json::to_value(evaluate(Path::new(ROOT), family, &alias)).unwrap()["score"],
            0
        );
        for f in r.dataset.join("fixture").read_dir().unwrap() {
            let f = f.unwrap();
            let target = r.dir.path().join(f.file_name());
            if target == r.filename() {
                continue;
            }
            fs::remove_file(&target).unwrap();
            std::os::unix::fs::symlink(f.path(), &target).unwrap();
            assert_eq!(r.report()["score"], 0);
            fs::remove_file(&target).unwrap();
            fs::copy(f.path(), target).unwrap();
        }
        assert_eq!(r.report()["standing"], "ACCEPTED");
    }
}

#[test]
fn marker_evidence_must_not_turn_ignored_comparisons_into_true() {
    let r = Run::new(Family::Closure);
    // Compared with packaging 26.4 on all four fixture targets, except the
    // explicitly unsupported implementation-specific escape.
    // Invalid comparison errors, dead/undefined guards and legal string membership
    // are separate cases; a parser warning is never authorization to erase a guard.
    for (marker, score) in [
        ("python_version == 'bad'", 0),
        ("python_version < 'bad'", 0),
        ("python_version > 'bad'", 0),
        ("python_version ~= 'bad'", 0),
        ("'x' == 'y'", 0),
        ("sys_platform ~= 'linux'", 0),
        ("'linux' ~= sys_platform", 0),
        ("python_version == python_version", 0),
        ("sys_platform == sys_platform", 0),
        ("'3.14' ~= python_version", 2),
        ("'3.14' <= python_version", 4),
        ("sys_platform === 'linux'", 0),
        ("python_version in '3.14\\x'", 0),
        ("python_version === '03.14'", 0),
        ("'03.14' === python_version", 0),
        ("' 3.14 ' === python_version", 0),
        (
            "python_version === ' 3.14 ' or python_version === '3.15'",
            4,
        ),
        ("'3.14' === python_version", 2),
        ("python_version ~= 'bad' or sys_platform == 'linux'", 0),
        ("python_version not in '3.14.1,3.15.1'", 0),
        ("sys_platform < 'z'", 0),
        ("python_version in '3.143.15'", 4),
        ("python_version in '3.14.1,3.15.1'", 4),
        ("python_version in '3.14,3.15'", 4),
        ("'3.14' in python_version or '3.15' in python_version", 4),
        ("sys.platform == 'linux' or sys.platform == 'win32'", 4),
        ("sys_platform <= 'linux' or sys_platform >= 'win32'", 4),
        ("python_version >= '3.14'", 4),
        ("python_version != 'bad'", 4),
    ] {
        fs::write(
            r.filename(),
            format!(
                "demo-sdk==2.4; {marker}\ndemo-base==2.0\ndemo-ipc==312; sys_platform == 'win32'\n"
            ),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_evaluate"))
            .current_dir(ROOT)
            .arg("007")
            .arg(r.dir.path())
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(if score == 4 { 0 } else { 1 }),
            "{marker}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["score"], score, "{marker}: {report}");
        if score == 2 {
            assert_eq!(
                report["incorrectCaseIds"],
                json!(["linux-3.15", "win32-3.15"])
            );
        }
    }
}

// Frozen independent oracle: packaging 26.4's four target truth masks.
// Each hexadecimal digit denotes one literal, with bit order
// linux-3.14, linux-3.15, win32-3.14, win32-3.15 (least-significant first).
// Undefined comparisons have mask zero. No Python runtime is needed in CI.
#[test]
fn marker_atom_matrix_matches_independent_finite_truth_masks() {
    let r = Run::new(Family::Closure);
    const VALUES: [&str; 21] = [
        "linux",
        "win32",
        "bad",
        "",
        "3",
        "3.14",
        "3.15",
        "3.14.0",
        "03.14",
        "3.14.1",
        "3.13",
        "3.16",
        "3.14.*",
        "3.*",
        "3.143.15",
        "3.14,3.15",
        "3.14.1,3.15.1",
        "3.14rc1",
        "3.14+local",
        "3.15.dev2",
        " 3.14 ",
    ];
    const OPS: [&str; 10] = [
        "<", "<=", "==", "!=", ">=", ">", "~=", "===", "in", "not in",
    ];
    const TARGETS: [&str; 4] = ["linux-3.14", "linux-3.15", "win32-3.14", "win32-3.15"];
    const TABLE: [(&str, bool, [&str; 10]); 4] = [
        (
            "python_version",
            false,
            [
                "00000050050f00f000050",
                "000005f5550f00f000055",
                "000005a550005f0000005",
                "fffffa5aafffa0ffffffa",
                "0000ffaffaf000000f0af",
                "0000fa0aaaf000000f0aa",
                "00000fa5f0f000000f0af",
                "000005a00000000000005",
                "000005a5550050fff55a5",
                "fffffa5aaaffaf000aa5a",
            ],
        ),
        (
            "python_version",
            true,
            [
                "0000fa0aaaf000000aa0a",
                "0000ffaffaf000000ffaf",
                "000005a55000000000505",
                "0000fa5aafff00f00fafa",
                "000005f5550f00f000555",
                "00000050050f00f000050",
                "000005f5550f00f000555",
                "000005a00000000000000",
                "000ff5a00000000000000",
                "fff00a5ffffffffffffff",
            ],
        ),
        (
            "sys_platform",
            false,
            [
                "000000000000000000000",
                "3c0000000000000000000",
                "3c0000000000000000000",
                "c3fffffffffffffffffff",
                "3c0000000000000000000",
                "000000000000000000000",
                "000000000000000000000",
                "000000000000000000000",
                "3c0000000000000000000",
                "c3fffffffffffffffffff",
            ],
        ),
        (
            "sys_platform",
            true,
            [
                "000000000000000000000",
                "3c0000000000000000000",
                "3c0000000000000000000",
                "c3fffffffffffffffffff",
                "3c0000000000000000000",
                "000000000000000000000",
                "000000000000000000000",
                "000000000000000000000",
                "3c0fc0000000000000000",
                "c3f03ffffffffffffffff",
            ],
        ),
    ];
    let mut checked = 0usize;
    for (field, reverse, masks) in TABLE {
        for (op, mask_row) in OPS.into_iter().zip(masks) {
            assert_eq!(mask_row.len(), VALUES.len());
            for (literal, digit) in VALUES.into_iter().zip(mask_row.chars()) {
                let quoted = format!("'{literal}'");
                let (lhs, rhs) = if reverse {
                    (quoted.as_str(), field)
                } else {
                    (field, quoted.as_str())
                };
                let marker = format!("{lhs} {op} {rhs}");
                fs::write(r.filename(),format!("demo-sdk==2.4; {marker}\ndemo-base==2.0\ndemo-ipc==312; sys_platform == 'win32'\n")).unwrap();
                let mask = digit.to_digit(16).unwrap();
                let report = r.report();
                assert_eq!(report["score"], mask.count_ones(), "{marker}: {report}");
                assert_eq!(
                    report["standing"],
                    if mask == 15 { "ACCEPTED" } else { "REJECTED" },
                    "{marker}"
                );
                if let Some(wrong) = report.get("incorrectCaseIds") {
                    let expected: Vec<_> = TARGETS
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| mask & (1u32 << i) == 0)
                        .map(|(_, n)| *n)
                        .collect();
                    assert_eq!(wrong, &json!(expected), "{marker}");
                } else {
                    assert_eq!(mask, 0, "{marker}");
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 840);
}

#[test]
fn non_ascii_marker_spaces_cannot_disappear_during_projection() {
    let r = Run::new(Family::Closure);
    for (root, score) in [
        ("\u{00a0}demo-sdk==2.4", 0),
        ("demo-sdk==2.4\u{00a0}", 0),
        ("demo-sdk\u{00a0}==2.4", 0),
        (
            "demo-sdk==2.4;python_version == '3.14'\u{00a0}or python_version == '3.15'",
            0,
        ),
        ("demo-sdk==2.4;python_version >= '3.14'\u{00a0}", 0),
        ("demo-sdk==2.4;\u{00a0}python_version >= '3.14'", 0),
        ("demo-sdk==2.4;sys_platform in 'linux\u{00a0}win32'", 4),
        ("\tdemo-sdk==2.4; python_version >= '3.14'\t", 4),
    ] {
        fs::write(
            r.filename(),
            format!("{root}\ndemo-base==2.0\ndemo-ipc==312; sys_platform == 'win32'\n"),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_evaluate"))
            .current_dir(ROOT)
            .arg("007")
            .arg(r.dir.path())
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(if score == 4 { 0 } else { 1 }),
            "{root:?} {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["score"],
            score,
            "{root:?}"
        );
    }
}
