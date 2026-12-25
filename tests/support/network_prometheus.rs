//! Shared independent Prometheus fixture for the real SDK and native Codex clients.
use serde_json::json;
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

pub fn serve_prometheus(
    listener: TcpListener,
    include_unavailable_wsl: bool,
) -> (f64, TcpListener) {
    listener.set_nonblocking(true).unwrap();
    let s = r#"{lane!=""}"#;
    let w = r#"{job=~"blackbox-.*",job!="blackbox-exporter",lane=""}"#;
    let expressions = [
        format!("up{s} and (time()-timestamp(up{s}) <= 300)"),
        format!("probe_success{s}"),
        format!("timestamp(probe_success{s})"),
        format!("up{w} and (time()-timestamp(up{w}) <= 300)"),
    ];
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut first = None;
    for (n, expected) in expressions
        .iter()
        .take(if include_unavailable_wsl { 4 } else { 3 })
        .enumerate()
    {
        let mut conn = loop {
            match listener.accept() {
                Ok((conn, _)) => break conn,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(3))
                }
                Err(e) => panic!("fixture expected {expected}: {e}"),
            }
        };
        // Accepted sockets may inherit nonblocking mode on Windows.
        conn.set_nonblocking(false).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        conn.set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&conn);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut parts = line.split_whitespace();
        assert_eq!(parts.next(), Some("GET"));
        let path = parts.next().unwrap();
        let url = url::Url::parse(&format!("http://localhost{path}")).unwrap();
        assert_eq!(url.path(), "/api/v1/query");
        let pairs = url.query_pairs().collect::<HashMap<_, _>>();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs["query"].as_ref(), expected);
        let at = pairs["time"].parse::<f64>().unwrap();
        assert!(at.is_finite());
        if n != 3 {
            assert_eq!(*first.get_or_insert(at), at);
        }
        for line in reader.lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        let mut rows = Vec::new();
        for i in 0..4 {
            let value = match n {
                0 => {
                    if i == 3 {
                        "0".to_owned()
                    } else {
                        "1".to_owned()
                    }
                }
                1 => {
                    if i == 2 {
                        "0".to_owned()
                    } else {
                        "1".to_owned()
                    }
                }
                _ => format!("{}", at - 1.),
            };
            rows.push(json!({"metric":{"job":"probe","instance":format!("private-target-{i}"),"lane":"windows"},"value":[at,value]}));
        }
        let body = if n == 3 {
            json!({"status":"error","error":"synthetic source unavailable"})
        } else {
            json!({"status":"success","data":{"resultType":"vector","result":rows}})
        }
        .to_string();
        write!(
            conn,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    }
    (first.unwrap(), listener)
}

pub fn assert_no_connections(listener: &TcpListener, reason: &str) {
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().expect_err(reason).kind(),
        io::ErrorKind::WouldBlock
    );
}
