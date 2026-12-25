//! Read-only, bounded aggregation of a single loopback Prometheus primary.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU16,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const DEFAULT_PORT: u16 = 9090;
const MAX_AGE: u16 = 300;
const MAX_BODY: u64 = 2_097_152;
const MAX_VECTOR: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Windows,
    Wsl,
}

// A JSON scope is a string, not the alternate externally-tagged {"windows":null}.
impl<'de> Deserialize<'de> for Scope {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = String::deserialize(d)?;
        <Self as clap::ValueEnum>::from_str(&value, false).map_err(serde::de::Error::custom)
    }
}

impl Scope {
    fn selector(self) -> &'static str {
        match self {
            Self::Windows => r#"{lane!=""}"#,
            Self::Wsl => r#"{job=~"blackbox-.*",job!="blackbox-exporter",lane=""}"#,
        }
    }
    fn accepts(self, labels: &Labels) -> bool {
        let has_lane = labels.get("lane").is_some_and(|s| !s.is_empty());
        match self {
            Self::Windows => has_lane,
            Self::Wsl => {
                !has_lane
                    && labels.get("job").is_some_and(|job| {
                        job.starts_with("blackbox-") && job != "blackbox-exporter"
                    })
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum State {
    Healthy,
    Degraded,
    Unknown,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub healthy: u32,
    pub failed: u32,
    pub unknown: u32,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Observation {
    #[cfg_attr(feature = "mcp", schemars(extend("const"=1)))]
    schema_version: u8,
    scope: Scope,
    observed_at: f64,
    #[cfg_attr(feature = "mcp", schemars(extend("const"=300)))]
    max_age_seconds: u16,
    pub state: State,
    pub counts: Counts,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Unavailable {
    #[cfg_attr(feature = "mcp", schemars(extend("const"=1)))]
    schema_version: u8,
    scope: Scope,
    #[cfg_attr(feature = "mcp", schemars(extend("const"="UNKNOWN")))]
    state: State,
    #[cfg_attr(feature = "mcp", schemars(extend("const"="OBSERVATION_UNAVAILABLE")))]
    error: &'static str,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "mcp", schemars(extend("type"="object")))]
#[serde(untagged)]
pub enum Readout {
    Observed(Observation),
    Unavailable(Unavailable),
}

impl Readout {
    pub fn unavailable(scope: Scope) -> Self {
        Self::Unavailable(Unavailable {
            schema_version: 1,
            scope,
            state: State::Unknown,
            error: "OBSERVATION_UNAVAILABLE",
        })
    }
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Observed(o) if o.state == State::Healthy => 0,
            Self::Observed(o) if o.state == State::Degraded => 1,
            _ => 2,
        }
    }
}

type Labels = BTreeMap<String, String>;
type Samples = BTreeMap<Labels, f64>;
#[derive(Debug, Deserialize)]
pub struct Sample {
    metric: Labels,
    value: (f64, String),
}

#[derive(Debug, Clone, Copy)]
pub struct InvalidObservation;
impl std::fmt::Display for InvalidObservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid observation")
    }
}
impl std::error::Error for InvalidObservation {}

fn samples(rows: Vec<Sample>, at: f64, scope: Scope) -> Result<Samples, InvalidObservation> {
    if rows.len() > MAX_VECTOR {
        return Err(InvalidObservation);
    }
    let mut samples = Samples::new();
    let magnitude = at.abs();
    let ulp = if magnitude == f64::MAX {
        magnitude - magnitude.next_down()
    } else {
        magnitude.next_up() - magnitude
    };
    for Sample {
        mut metric,
        value: (evaluated, raw),
    } in rows
    {
        metric.remove("__name__");
        if !["job", "instance"]
            .iter()
            .all(|name| metric.get(*name).is_some_and(|s| !s.is_empty()))
            || !scope.accepts(&metric)
            || !evaluated.is_finite()
            || (evaluated - at).abs() > 0.001 + ulp
        {
            return Err(InvalidObservation);
        }
        let value = raw.trim().parse::<f64>().map_err(|_| InvalidObservation)?;
        if !value.is_finite() || samples.insert(metric, value).is_some() {
            return Err(InvalidObservation);
        }
    }
    Ok(samples)
}

/// Classify exactly one instant, joining by the full label set except the metric name.
/// Empty/missing/stale evidence is unknown, never healthy.
pub fn classify(
    scope: Scope,
    at: f64,
    up: Vec<Sample>,
    probes: Vec<Sample>,
    timestamps: Vec<Sample>,
) -> Result<Observation, InvalidObservation> {
    if !at.is_finite() {
        return Err(InvalidObservation);
    }
    let (u, p, t) = (
        samples(up, at, scope)?,
        samples(probes, at, scope)?,
        samples(timestamps, at, scope)?,
    );
    if !u.values().chain(p.values()).all(|v| *v == 0. || *v == 1.) {
        return Err(InvalidObservation);
    }
    let mut counts = Counts::default();
    for key in u
        .keys()
        .chain(p.keys())
        .chain(t.keys())
        .collect::<BTreeSet<_>>()
    {
        match (u.get(key), p.get(key), t.get(key)) {
            (Some(&1.), Some(probe), Some(ts))
                if (0.0..=f64::from(MAX_AGE)).contains(&(at - ts)) =>
            {
                if *probe == 1. {
                    counts.healthy += 1;
                } else {
                    counts.failed += 1;
                }
            }
            _ => counts.unknown += 1,
        }
    }
    let state = if counts.failed != 0 {
        State::Degraded
    } else if counts.unknown != 0 || counts.healthy == 0 {
        State::Unknown
    } else {
        State::Healthy
    };
    Ok(Observation {
        schema_version: 1,
        scope,
        observed_at: at,
        max_age_seconds: MAX_AGE,
        state,
        counts,
    })
}

#[derive(Deserialize)]
struct Envelope {
    status: String,
    warnings: Option<Vec<String>>,
    data: VectorData,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VectorData {
    result_type: String,
    result: Vec<Sample>,
}

fn read_at(
    scope: Scope,
    port: NonZeroU16,
    at: f64,
) -> Result<Observation, Box<dyn std::error::Error>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let url = format!("http://127.0.0.1:{port}/api/v1/query");
    let time = at.to_string();
    let query = |expression: &str| -> Result<Vec<Sample>, Box<dyn std::error::Error>> {
        let mut response = agent
            .get(&url)
            .query("query", expression)
            .query("time", &time)
            .call()?;
        if !response.status().is_success() {
            return Err(InvalidObservation.into());
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_vec()?;
        // Serde accepts positional arrays for derived structs. Prometheus requires
        // objects at the envelope, data and sample boundaries. Establish that
        // contract before typed deserialization; also reject duplicate JSON keys.
        let wire = crate::strict_json::from_slice(&bytes)?;
        let rows = wire
            .as_object()
            .and_then(|root| root.get("data"))
            .and_then(serde_json::Value::as_object)
            .and_then(|data| data.get("result"))
            .and_then(serde_json::Value::as_array)
            .ok_or(InvalidObservation)?;
        if rows.len() > MAX_VECTOR || !rows.iter().all(serde_json::Value::is_object) {
            return Err(InvalidObservation.into());
        }
        let envelope: Envelope = serde_json::from_value(wire)?;
        if envelope.status != "success"
            || envelope.warnings.is_some_and(|w| !w.is_empty())
            || envelope.data.result_type != "vector"
        {
            return Err(InvalidObservation.into());
        }
        Ok(envelope.data.result)
    };
    let selector = scope.selector();
    let up = format!("up{selector}");
    let probe = format!("probe_success{selector}");
    Ok(classify(
        scope,
        at,
        query(&format!("{up} and (time()-timestamp({up}) <= {MAX_AGE})"))?,
        query(&probe)?,
        query(&format!("timestamp({probe})"))?,
    )?)
}

/// No user-selectable host, path, query, proxy, or redirect destination.
pub fn read(scope: Scope, port: NonZeroU16) -> Readout {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| read_at(scope, port, d.as_secs_f64()).ok())
        .map(Readout::Observed)
        .unwrap_or_else(|| Readout::unavailable(scope))
}
