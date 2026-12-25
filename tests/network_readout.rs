use ordivon::network::{Scope, State, classify};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Output},
    thread,
};

fn sample(name: &str, value: &str) -> Value {
    json!({"metric":{"job":"blackbox-unit","instance":name,"lane":"test"},"value":[1000,value]})
}
fn outcome(scope: Scope, at: f64, rows: [Vec<Value>; 3]) -> Option<ordivon::network::Observation> {
    let [u, p, t] = rows;
    classify(
        scope,
        at,
        serde_json::from_value(json!(u)).ok()?,
        serde_json::from_value(json!(p)).ok()?,
        serde_json::from_value(json!(t)).ok()?,
    )
    .ok()
}
#[test]
fn failures_take_precedence_and_metric_names_are_not_instance_identity() {
    let mut up = sample("private-target", "1");
    up["metric"]["__name__"] = json!("up");
    let mut p = sample("private-target", "0");
    p["metric"]["__name__"] = json!("probe_success");
    let result = outcome(
        Scope::Windows,
        1000.,
        [
            vec![up, sample("b", "1"), sample("missing", "1")],
            vec![p, sample("b", "1")],
            vec![sample("private-target", "995"), sample("b", "995")],
        ],
    )
    .unwrap();
    assert_eq!(result.state, State::Degraded);
    let projection = serde_json::to_value(result).unwrap();
    assert_eq!(
        projection,
        json!({"schemaVersion":1,"scope":"windows","observedAt":1000.0,"maxAgeSeconds":300,"state":"DEGRADED","counts":{"healthy":1,"failed":1,"unknown":1}})
    );
    assert!(!projection.to_string().contains("private-target"));
}
#[test]
fn missing_stale_future_or_scrape_down_is_unknown() {
    let ids = ["missing", "stale", "future", "down", "edge"];
    let result = outcome(
        Scope::Windows,
        1000.,
        [
            ids.iter()
                .map(|id| sample(id, if *id == "down" { "0" } else { "1" }))
                .collect(),
            ids[1..].iter().map(|id| sample(id, "1")).collect(),
            vec![
                sample("stale", "699.9"),
                sample("future", "1000.1"),
                sample("down", "999"),
                sample("edge", "700"),
            ],
        ],
    )
    .unwrap();
    assert_eq!(result.state, State::Unknown);
    assert_eq!(
        (
            result.counts.unknown,
            result.counts.healthy,
            result.counts.failed
        ),
        (4, 1, 0)
    );
}
#[test]
fn empty_and_orphan_observations_are_not_healthy() {
    for rows in [
        [vec![], vec![], vec![]],
        [vec![], vec![sample("x", "0")], vec![]],
        [vec![], vec![], vec![sample("x", "998")]],
    ] {
        assert_eq!(
            outcome(Scope::Windows, 1000., rows).unwrap().state,
            State::Unknown
        );
    }
}
#[test]
fn duplicate_series_nonfinite_and_nonbinary_fail_closed() {
    for bad in [
        vec![sample("x", "1"), sample("x", "0")],
        vec![sample("x", "NaN")],
        vec![sample("x", "Infinity")],
        vec![sample("x", "2")],
    ] {
        assert!(
            outcome(
                Scope::Windows,
                1000.,
                [vec![sample("x", "1")], bad, vec![sample("x", "999")]]
            )
            .is_none()
        );
    }
    let valid = [
        vec![sample("x", "1")],
        vec![sample("x", "1")],
        vec![sample("x", "999")],
    ];
    assert!(outcome(Scope::Windows, f64::NAN, valid.clone()).is_none());
    assert_eq!(
        outcome(Scope::Windows, 1000., valid).unwrap().state,
        State::Healthy
    );
}
#[test]
fn scope_is_checked_for_every_vector_not_just_up() {
    for which in 0..3 {
        let mut rows = [vec![], vec![], vec![]];
        let mut x = sample("a", "1");
        rows[which] = vec![x.clone()];
        assert!(outcome(Scope::Wsl, 1000., rows.clone()).is_none());
        x["metric"]["lane"] = json!("");
        rows[which] = vec![x.clone()];
        assert!(outcome(Scope::Windows, 1000., rows.clone()).is_none());
        for job in ["blackbox-exporter", "wrong-job", ""] {
            x["metric"]["job"] = json!(job);
            rows[which] = vec![x.clone()];
            assert!(outcome(Scope::Wsl, 1000., rows.clone()).is_none());
        }
        x["metric"]["job"] = json!("blackbox-lane");
        x["metric"].as_object_mut().unwrap().remove("lane");
        rows[which] = vec![x];
        assert_eq!(
            outcome(Scope::Wsl, 1000., rows).unwrap().state,
            State::Unknown
        );
    }
}
#[test]
fn exact_pair_shape_and_integral_or_floating_evaluation_timestamp_required() {
    for pair in [
        json!([]),
        json!([1000]),
        json!([1000, "1", "extra"]),
        json!("1000"),
        json!({"0":1000,"1":"1"}),
        json!([null, "1"]),
        json!([true, "1"]),
        json!(["1000", "1"]),
        json!([999.0, "1"]),
    ] {
        let mut x = sample("x", "1");
        x["value"] = pair;
        assert!(outcome(Scope::Windows, 1000., [vec![x], vec![], vec![]]).is_none());
    }
}
#[test]
fn metric_values_are_numeric_strings_only_all_three_vectors() {
    for bad in [
        json!(true),
        json!(false),
        json!(1),
        json!(0),
        json!(1.0),
        json!(null),
    ] {
        for which in 0..3 {
            let mut rows = [
                vec![sample("x", "1")],
                vec![sample("x", "1")],
                vec![sample("x", "999")],
            ];
            rows[which][0]["value"][1] = bad.clone();
            assert!(outcome(Scope::Windows, 1000., rows).is_none());
        }
    }
}
#[test]
fn legal_millisecond_rounding_and_misaligned_result() {
    let mut rows = [
        vec![sample("a", "1")],
        vec![sample("a", "0")],
        vec![sample("a", "999")],
    ];
    for rs in &mut rows {
        rs[0]["value"][0] = json!(1000.001);
    }
    assert_eq!(
        outcome(Scope::Windows, 1000.0018, rows.clone())
            .unwrap()
            .counts
            .failed,
        1
    );
    rows[2][0]["value"][0] = json!(1000);
    assert!(outcome(Scope::Windows, 1000.0018, rows).is_none());
}
#[test]
fn invalid_labels_and_oversize_vector_fail_closed() {
    for metric in [
        json!({}),
        json!({"job":"j","instance":"","lane":"x"}),
        json!({"job":"j","instance":"i","lane":true}),
    ] {
        let mut x = sample("a", "1");
        x["metric"] = metric;
        assert!(outcome(Scope::Windows, 1000., [vec![x], vec![], vec![]]).is_none());
    }
    let rows = (0..4097).map(|i| sample(&i.to_string(), "1")).collect();
    assert!(outcome(Scope::Windows, 1000., [rows, vec![], vec![]]).is_none());
}

fn cli_one_response(reply: impl FnOnce(String) -> String + Send + 'static) -> Output {
    cli_responses([reply])
}
fn cli_responses<const N: usize, F: FnOnce(String) -> String + Send + 'static>(
    replies: [F; N],
) -> Output {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let handle = thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        for reply in replies {
            let mut conn = loop {
                match listener.accept() {
                    Ok((conn, _)) => break conn,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        thread::sleep(std::time::Duration::from_millis(4))
                    }
                    Err(e) => panic!("expected loopback request: {e}"),
                }
            };
            // Accepted sockets may inherit nonblocking mode on Windows.
            conn.set_nonblocking(false).unwrap();
            conn.set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            conn.set_write_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&conn);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            assert!(request.starts_with("GET /api/v1/query?"));
            for line in reader.lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            // The client may legitimately close after reading an oversize Content-Length.
            let _ = conn.write_all(reply(request).as_bytes());
        }
    });
    let output = Command::new(env!("CARGO_BIN_EXE_network_readout"))
        .args(["windows", "--port", &port])
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("http_proxy", "http://127.0.0.1:1")
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .output()
        .expect("compiled native network readout");
    handle.join().unwrap();
    output
}
fn http_body(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}
fn assert_unavailable(output: Output) {
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"schemaVersion":1,"scope":"windows","state":"UNKNOWN","error":"OBSERVATION_UNAVAILABLE"})
    );
}
#[test]
fn malformed_primary_returns_exact_unknown_projection_and_exit_two() {
    for body in [
        "[]",
        r#"{"status":"error","data":{"resultType":"vector","result":[]}}"#,
        r#"{"status":"success","warnings":["partial"],"data":{"resultType":"vector","result":[]}}"#,
        r#"{"status":"success","data":{"resultType":"matrix","result":[]}}"#,
    ] {
        assert_unavailable(cli_one_response(move |_| http_body(body)));
    }
}
#[test]
fn malformed_boolean_sample_is_unknown_even_over_the_real_cli() {
    assert_unavailable(cli_one_response(|line| {
        let time = line
            .split("&time=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        let body = json!({"status":"success","data":{"resultType":"vector","result":[{"metric":{"job":"test","instance":"private","lane":"windows"},"value":[time,true]}]}});
        http_body(&body.to_string())
    }));
}
#[test]
fn oversize_response_and_redirect_fail_closed_without_following() {
    assert_unavailable(cli_one_response(|_| http_body(&" ".repeat(2_097_153))));
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let dest = trap.local_addr().unwrap();
    assert_unavailable(cli_one_response(move |_| {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{dest}/unexpected\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        )
    }));
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[test]
fn port_and_scope_are_closed_command_line_arguments() {
    for args in [
        vec!["windows", "--port", "0"],
        vec!["wsl", "--port", "65536"],
        vec!["Windows"],
        vec!["windows", "--path", "/"],
    ] {
        assert_eq!(
            Command::new(env!("CARGO_BIN_EXE_network_readout"))
                .args(args)
                .output()
                .unwrap()
                .status
                .code(),
            Some(2)
        );
    }
}
#[test]
fn out_of_range_trusted_startup_port_is_a_structured_cli_unavailable() {
    for port in ["0", "65536", "-1"] {
        assert_unavailable(
            Command::new(env!("CARGO_BIN_EXE_network_readout"))
                .args(["windows", "--port", port])
                .output()
                .unwrap(),
        );
    }
}

#[test]
fn successful_http_reads_have_three_distinct_cli_exit_codes() {
    for (up, probe, expected_state, status) in [
        ("1", "1", "HEALTHY", 0),
        ("1", "0", "DEGRADED", 1),
        ("0", "1", "UNKNOWN", 2),
    ] {
        let replies = std::array::from_fn::<_, 3, _>(|n| {
            move |request: String| {
                let time = request
                    .split("&time=")
                    .nth(1)
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap();
                let val = match n {
                    0 => up.to_owned(),
                    1 => probe.to_owned(),
                    _ => format!("{}", time - 1.),
                };
                let body = json!({"status":"success","data":{"resultType":"vector","result":[{"metric":{"job":"test","instance":"hidden","lane":"windows"},"value":[time,val]}]}});
                http_body(&body.to_string())
            }
        });
        let output = cli_responses(replies);
        assert_eq!(output.status.code(), Some(status));
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["state"], expected_state);
        assert!(value.get("counts").is_some());
        assert!(value.get("error").is_none());
    }
}

#[test]
fn positional_arrays_cannot_impersonate_prometheus_objects() {
    // Make only the final reply malformed; losing the HTTP fixture before the
    // second query must not accidentally qualify a rejecting client.
    for invalid_position in 0..3 {
        let replies = std::array::from_fn::<_, 3, _>(|n| {
            move |request: String| {
                let t = request
                    .split("&time=")
                    .nth(1)
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap();
                let metric = json!({"job":"test","instance":"synthetic","lane":"windows"});
                let pair = json!([
                    t,
                    if n == 2 {
                        t.to_string()
                    } else {
                        "1".to_owned()
                    }
                ]);
                let row = if n == 2 && invalid_position == 2 {
                    json!([metric, pair])
                } else {
                    json!({"metric":metric,"value":pair})
                };
                let data = if n == 2 && invalid_position == 1 {
                    json!(["vector", [row]])
                } else {
                    json!({"resultType":"vector","result":[row]})
                };
                let reply = if n == 2 && invalid_position == 0 {
                    json!(["success", [], data])
                } else {
                    json!({"status":"success","data":data})
                };
                http_body(&reply.to_string())
            }
        });
        assert_unavailable(cli_responses(replies));
    }
}
