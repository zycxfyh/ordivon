use serde_json::{Value, json};

const STEPS: [&str; 6] = [
    "candidateQualification",
    "activation",
    "freshProcess",
    "consumer",
    "rollback",
    "retirement",
];

fn binding(reference: Option<&str>, digest: Option<&str>, standing: &str) -> Value {
    json!({"reference":reference, "digest":digest, "standing":standing})
}
fn verified(reference: &str, digest: &str) -> Value {
    binding(Some(reference), Some(digest), "VERIFIED")
}
fn unresolved() -> Value {
    binding(None, None, "UNESTABLISHED")
}
fn positive() -> Value {
    let mut row = json!({
        "component": "synthetic", "scope": "fixture", "manager": "native",
        "installedVersion": "2", "candidateVersion": "2", "previousVersion": "1",
        "oldConsumers": 0, "evidence": ["synthetic test only"], "next": "none",
        "installedBinding": verified("native:installed/demo-2", &format!("sha256:{}", "a".repeat(64))),
        "candidateBinding": verified("git:demo/source", &format!("git:{}", "b".repeat(40))),
        "rollbackBinding": verified("alpm:demo-1.pkg.tar.zst", &format!("sha256:{}", "c".repeat(64)))
    });
    for step in STEPS {
        row[step] = json!("VERIFIED");
    }
    row
}
fn set(mut row: Value, fields: &[(&str, Value)]) -> Value {
    for (key, value) in fields {
        row[*key] = value.clone();
    }
    row
}
fn states() -> (Value, Value, Value) {
    let pending = set(
        positive(),
        &[
            ("consumer", json!("PENDING")),
            ("rollback", json!("PENDING")),
            ("retirement", json!("PENDING")),
            ("oldConsumers", Value::Null),
            ("rollbackBinding", unresolved()),
        ],
    );
    let mut nullable = set(
        positive(),
        &[
            ("candidateVersion", Value::Null),
            ("previousVersion", Value::Null),
            ("oldConsumers", Value::Null),
            ("installedBinding", unresolved()),
            ("candidateBinding", unresolved()),
            ("rollbackBinding", unresolved()),
        ],
    );
    for step in STEPS {
        nullable[step] = json!("PENDING");
    }
    let independent = set(
        positive(),
        &[
            ("installedVersion", json!("1")),
            (
                "installedBinding",
                binding(Some("native:old-source"), None, "FAILED"),
            ),
            ("activation", json!("PENDING")),
            ("freshProcess", json!("PENDING")),
            ("consumer", json!("PENDING")),
            ("retirement", json!("PENDING")),
            ("oldConsumers", Value::Null),
        ],
    );
    (pending, nullable, independent)
}
fn validator() -> jsonschema::Validator {
    let schema: Value =
        serde_json::from_str(include_str!("../contracts/release-readback.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}
#[test]
fn accepts_independently_qualified_or_pending_states() {
    let (pending, nullable, independent) = states();
    let cases = [
        ("complete", positive()),
        ("pending", pending),
        ("nullable-before-activation", nullable.clone()),
        (
            "candidate-and-rollback-independent-of-old-installed-source",
            independent,
        ),
        (
            "sha256-git-object-id",
            set(
                positive(),
                &[(
                    "candidateBinding",
                    verified("git:demo/sha256-repo", &format!("git:{}", "d".repeat(64))),
                )],
            ),
        ),
        (
            "installed-npm-sha512",
            set(
                nullable,
                &[(
                    "installedBinding",
                    verified("npm:demo@2", &format!("sha512:{}", "a".repeat(128))),
                )],
            ),
        ),
    ];
    let validator = validator();
    for (label, row) in cases {
        let input = json!([row]);
        assert!(
            validator.is_valid(&input),
            "{label}: {:?}",
            validator.iter_errors(&input).collect::<Vec<_>>()
        );
    }
}
#[test]
fn cannot_claim_retirement_without_every_independent_obligation() {
    let validator = validator();
    let fields = STEPS[..5]
        .iter()
        .map(|step| (*step, json!("PENDING")))
        .chain([
            ("consumer", json!("FAILED")),
            ("oldConsumers", json!(1)),
            ("oldConsumers", Value::Null),
            ("candidateVersion", Value::Null),
            ("previousVersion", Value::Null),
        ]);
    for (field, bad) in fields {
        assert!(
            !validator.is_valid(&json!([set(positive(), &[(field, bad.clone())])])),
            "{field} {bad}"
        );
    }
}
#[test]
fn rejects_false_green_and_bad_artifact_identity() {
    let (pending, nullable, independent) = states();
    let mut generic = positive();
    generic
        .as_object_mut()
        .unwrap()
        .retain(|key, _| !key.ends_with("Binding"));
    let cases = [
        (
            "activation-empty-version",
            set(
                positive(),
                &[
                    ("candidateVersion", json!("")),
                    ("retirement", json!("PENDING")),
                ],
            ),
        ),
        (
            "retirement-empty-version",
            set(positive(), &[("previousVersion", json!(""))]),
        ),
        (
            "activation-without-qualification",
            set(
                positive(),
                &[
                    ("candidateQualification", json!("PENDING")),
                    ("retirement", json!("PENDING")),
                ],
            ),
        ),
        ("old-generic-all-verified", generic),
        (
            "standalone-qualification-no-version",
            set(independent.clone(), &[("candidateVersion", Value::Null)]),
        ),
        (
            "standalone-qualification-unestablished",
            set(independent.clone(), &[("candidateBinding", unresolved())]),
        ),
        (
            "standalone-qualification-failed",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    binding(Some("git:demo/source"), None, "FAILED"),
                )],
            ),
        ),
        (
            "mutable-reference-without-identity",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    binding(Some("latest"), None, "VERIFIED"),
                )],
            ),
        ),
        (
            "digest-invalid",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    verified("git:demo/source", "git:deadbeef"),
                )],
            ),
        ),
        (
            "digest-trailing-newline",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    verified("git:demo/source", &format!("git:{}\n", "a".repeat(40))),
                )],
            ),
        ),
        (
            "digest-field-omitted",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    json!({"reference":"git:demo/source","standing":"VERIFIED"}),
                )],
            ),
        ),
        (
            "digest-wrong-algorithm",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    verified("native:demo", &format!("md5:{}", "a".repeat(32))),
                )],
            ),
        ),
        (
            "sha512-wrong-length",
            set(
                nullable.clone(),
                &[(
                    "installedBinding",
                    verified("npm:demo@2", &format!("sha512:{}", "a".repeat(127))),
                )],
            ),
        ),
        (
            "sha512-trailing-newline",
            set(
                nullable,
                &[(
                    "installedBinding",
                    verified("npm:demo@2", &format!("sha512:{}\n", "a".repeat(128))),
                )],
            ),
        ),
        (
            "reference-whitespace",
            set(
                independent.clone(),
                &[(
                    "candidateBinding",
                    verified("  ", &format!("sha256:{}", "a".repeat(64))),
                )],
            ),
        ),
        (
            "activation-without-independent-installed-binding",
            set(
                pending,
                &[(
                    "installedBinding",
                    binding(Some("native:installed/demo-2"), None, "FAILED"),
                )],
            ),
        ),
        (
            "standalone-rollback-no-version",
            set(independent.clone(), &[("previousVersion", Value::Null)]),
        ),
        (
            "standalone-rollback-unestablished",
            set(independent.clone(), &[("rollbackBinding", unresolved())]),
        ),
        (
            "standalone-rollback-failed",
            set(
                independent.clone(),
                &[(
                    "rollbackBinding",
                    binding(Some("native:old-rollback"), None, "FAILED"),
                )],
            ),
        ),
        (
            "rollback-no-digest",
            set(
                independent,
                &[(
                    "rollbackBinding",
                    binding(Some("native:old-rollback"), None, "VERIFIED"),
                )],
            ),
        ),
    ];
    let validator = validator();
    for (label, row) in cases {
        assert!(!validator.is_valid(&json!([row])), "{label}");
    }
    for field in ["installedVersion", "candidateVersion", "previousVersion"] {
        assert!(
            !validator.is_valid(&json!([set(positive(), &[(field, json!(" \t\n"))])])),
            "blank {field}"
        );
    }
}
