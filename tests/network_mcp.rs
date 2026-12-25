//! Independent consumer: real SDK subprocess + bounded HTTP fixture, no application internals.
use rmcp::{ServiceExt, model::CallToolRequestParams, transport::TokioChildProcess};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

const TOOL: &str = "network_readout";
fn call(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}
fn serve_prometheus(listener: TcpListener) -> f64 {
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
    for (n, expected) in expressions.iter().enumerate() {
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
        let path = line.split_whitespace().nth(1).unwrap();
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
    first.unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn official_client_tests_published_schema_both_results_and_all_argument_controls() {
    tokio::time::timeout(Duration::from_secs(18),async {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let port=listener.local_addr().unwrap().port();
        let fixture=thread::spawn(move ||serve_prometheus(listener));
        let mut cmd=tokio::process::Command::new(env!("CARGO_BIN_EXE_network_mcp"));
        cmd.args(["--port",&port.to_string()]).env("HTTP_PROXY","http://127.0.0.1:1").env("http_proxy","http://127.0.0.1:1").env("NO_PROXY","").env("no_proxy","");
        let client=().serve(TokioChildProcess::new(cmd).unwrap()).await.unwrap();
        let tools=client.list_all_tools().await.unwrap();
        assert_eq!(tools.len(),1);
        let tool=&tools[0]; assert_eq!(tool.name,TOOL);
        let input=tool.schema_as_json_value();
        assert_eq!(input["additionalProperties"],false);
        assert_eq!(input["properties"].as_object().unwrap().keys().collect::<Vec<_>>(),vec!["scope"]);
        let hints=serde_json::to_value(tool.annotations.as_ref().unwrap()).unwrap();
        for (name,value) in [("readOnlyHint",true),("destructiveHint",false),("idempotentHint",true),("openWorldHint",false)] {assert_eq!(hints[name],value);}
        let schema=Value::Object(tool.output_schema.as_ref().unwrap().as_ref().clone());
        assert_eq!(schema["type"],"object");
        let validator=jsonschema::validator_for(&schema).unwrap();
        let mut responses=Vec::new();
        for scope in ["windows","wsl"] {
            let reply=client.call_tool(call(TOOL,json!({"scope":scope}))).await.unwrap();
            assert!(!reply.is_error.unwrap_or(false)); assert!(reply.content.is_empty());
            let value=reply.structured_content.expect("typed observation"); assert!(validator.is_valid(&value));
            responses.push(value);
        }
        let at=fixture.join().unwrap();
        assert_eq!(responses[0],json!({"schemaVersion":1,"scope":"windows","observedAt":at,"maxAgeSeconds":300,"state":"DEGRADED","counts":{"healthy":2,"failed":1,"unknown":1}}));
        assert_eq!(responses[1],json!({"schemaVersion":1,"scope":"wsl","state":"UNKNOWN","error":"OBSERVATION_UNAVAILABLE"}));
        for (index,key,bad) in [(0,"maxAgeSeconds",json!(299)),(0,"schemaVersion",json!(2)),(1,"error",json!("leak")),(1,"state",json!("HEALTHY")),(0,"privateTarget",json!("secret"))] {
            let mut wrong=responses[index].clone(); wrong[key]=bad;
            assert!(!validator.is_valid(&wrong),"ambiguous advertised schema: {wrong}");
        }
        for args in [json!({}),json!({"scope":"invalid"}),json!({"scope":1}),json!({"scope":"windows","port":9090}),json!({"scope":"windows","path":"/"}),json!({"scope":"windows","query":"up"}),json!({"scope":"Windows"}),json!({"scope":["windows"]}),json!({"scope":{"windows":null}}),json!({"scope":{"wsl":{}}})] {
            let bad=client.call_tool(call(TOOL,args)).await.unwrap();
            assert_eq!(bad.is_error,Some(true));assert_eq!(bad.content[0].as_text().unwrap().text,"INVALID_ARGUMENTS");assert!(bad.structured_content.is_none());
        }
        let bad=client.call_tool(call("arbitrary_host",json!({}))).await.unwrap();
        assert_eq!(bad.is_error,Some(true));assert_eq!(bad.content[0].as_text().unwrap().text,"UNKNOWN_TOOL");
        client.cancel().await.unwrap();
    }).await.expect("bounded stdio consumer");
}
