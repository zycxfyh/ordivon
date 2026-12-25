//! Bounded semantic qualification of release-readback.json, not release authority.
//! This quotient is valid for the current contract: cross-field conditions distinguish
//! VERIFIED from other well-formed stage states, VERIFIED from other well-formed
//! binding states, version presence, and zero from nonzero/unknown old consumers.
//! Malformed field shape, digest syntax, and incomplete bindings are separately tested
//! in release_readback.rs. Neither this enumeration nor schema validation proves
//! authentic identity, version equality, observed consumers, or release effects.
use serde_json::{Value, json};

const STAGES: [&str; 6] = [
    "candidateQualification",
    "activation",
    "freshProcess",
    "consumer",
    "rollback",
    "retirement",
];
const STANDINGS: [&str; 4] = ["VERIFIED", "PENDING", "FAILED", "NOT_APPLICABLE"];

#[derive(Clone, Copy, Debug)]
struct Prerequisites {
    installed_identity: bool,
    candidate_identity: bool,
    previous_identity: bool,
    candidate_version: Option<&'static str>,
    previous_version: Option<&'static str>,
    old_consumers: Option<u64>,
}

impl Prerequisites {
    fn qualified(&self, stages: &[&str; 6]) -> bool {
        let claims = stages.map(|s| s == "VERIFIED");
        let [
            candidate,
            activation,
            fresh_process,
            actual_consumer,
            rollback,
            _retirement,
        ] = claims;
        // Domain obligations are independent of the encoding (JSON Schema, Rust,
        // or another verifier). Qualification and rollback do not need the old
        // installed source to be known. Retirement needs each independent result.
        let candidate_ready = self.candidate_version.is_some() && self.candidate_identity;
        let activated_ready = candidate && self.installed_identity;
        let rollback_ready = self.previous_version.is_some() && self.previous_identity;
        let retired_ready = candidate
            && activation
            && fresh_process
            && actual_consumer
            && rollback
            && self.old_consumers == Some(0);
        let proven = [
            candidate_ready,
            activated_ready,
            true,
            true,
            rollback_ready,
            retired_ready,
        ];
        claims
            .into_iter()
            .zip(proven)
            .all(|(claim, proof)| !claim || proof)
    }

    fn fixture(&self, stages: &[&str; 6]) -> Value {
        fn binding(valid: bool, role: &str) -> Value {
            if valid {
                json!({"standing":"VERIFIED", "reference":format!("synthetic:{role}"),
                    "digest":format!("sha256:{}", "a".repeat(64))})
            } else {
                json!({"standing":"UNESTABLISHED","reference":null,"digest":null})
            }
        }
        let mut row = json!({
            "component":"synthetic","scope":"fixture","manager":"native",
            "installedVersion":"2","candidateVersion":self.candidate_version,
            "previousVersion":self.previous_version,"oldConsumers":self.old_consumers,
            "installedBinding":binding(self.installed_identity,"installed"),
            "candidateBinding":binding(self.candidate_identity,"candidate"),
            "rollbackBinding":binding(self.previous_identity,"rollback"),
            "evidence":["synthetic fixture"],"next":"none"
        });
        for (name, state) in STAGES.into_iter().zip(stages) {
            row[name] = json!(state);
        }
        json!([row])
    }

    fn check(&self, validator: &jsonschema::Validator, stages: &[&str; 6]) -> bool {
        let expected = self.qualified(stages);
        let input = self.fixture(stages);
        assert_eq!(
            validator.is_valid(&input),
            expected,
            "stage claims {stages:?}, prerequisites {self:?}, input {input}"
        );
        expected
    }
}

fn validator() -> jsonschema::Validator {
    let schema: Value =
        serde_json::from_str(include_str!("../contracts/release-readback.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn bit(mask: u8, index: usize) -> bool {
    (mask & (1 << index)) != 0
}

#[test]
fn retirement_and_independent_gate_prerequisites_exhaustive_quotient() {
    let validator = validator();
    let (mut cases, mut accepted) = (0, 0);
    for stage_mask in 0_u8..64 {
        let stages = std::array::from_fn(|i| STANDINGS[usize::from(!bit(stage_mask, i))]);
        for obligations in 0_u8..32 {
            for old_consumers in [None, Some(0), Some(1)] {
                let facts = Prerequisites {
                    installed_identity: bit(obligations, 0),
                    candidate_identity: bit(obligations, 1),
                    previous_identity: bit(obligations, 2),
                    candidate_version: bit(obligations, 3).then_some("2"),
                    previous_version: bit(obligations, 4).then_some("1"),
                    old_consumers,
                };
                cases += 1;
                accepted += usize::from(facts.check(&validator, &stages));
            }
        }
    }
    assert_eq!(
        (cases, accepted),
        (6_144, 661),
        "full finite abstraction cardinality"
    );
}

#[test]
fn all_four_stage_standings_with_ready_prerequisites() {
    let validator = validator();
    let facts = Prerequisites {
        installed_identity: true,
        candidate_identity: true,
        previous_identity: true,
        candidate_version: Some("2"),
        previous_version: Some("1"),
        old_consumers: Some(0),
    };
    let (mut cases, mut accepted) = (0, 0);
    for code in 0_usize..4_usize.pow(STAGES.len() as u32) {
        let stages = std::array::from_fn(|i| STANDINGS[(code >> (2 * i)) & 3]);
        cases += 1;
        accepted += usize::from(facts.check(&validator, &stages));
    }
    assert_eq!(
        (cases, accepted),
        (4_096, 2_497),
        "all six four-state stages"
    );
}
