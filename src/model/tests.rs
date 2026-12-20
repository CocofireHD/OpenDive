#[test]
fn effort_settings_are_model_specific() {
    for provider in [Provider::Gemini, Provider::Claude] {
        let mut m = Model {
            managed: None,
            provider,
            name: provider.default_model().to_owned(),
            key: None,
            endpoint: String::new(),
        };
        let v = m.body("Guide", &[], "abc");
        if provider == Provider::Gemini {
            assert_eq!(v["reasoning_effort"], "minimal");
        } else {
            assert_eq!(v["output_config"]["effort"], "low");
        }
        m.name = "different-model".into();
        let v = m.body("Guide", &[], "abc");
        assert!(v["output_config"].is_null() && v["reasoning_effort"].is_null());
    }
}

#[test]
fn accepts_only_one_text_block_with_optional_metadata() {
    let mut v = response(Provider::Claude);
    v["content"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"type":"thinking"}));
    assert!(Provider::Claude.decode(&v).is_ok());
    v["content"][0]["type"] = json!("tool_use");
    assert!(Provider::Claude.decode(&v).is_err());
}

use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

const CLICK: &str = r#"{"action":"click","x":888,"y":501}"#;
#[test]
fn rejects_bundles_fields_and_bad_coordinates() {
    for raw in [
        r#"{"action":"click","x":0,"y":-1}"#,
        r#"{"action":"point","x":1001,"y":20}"#,
        r#"{"action":"click","x":0,"y":0,"extra":"x"}"#,
        r#"{"action":"scroll","x":200,"y":800,"steps":-128}"#,
        r#"{"action":"type","text":"ok\nsubmit"}"#,
        r#"{"action":"type","text":"ab\u202Ecd"}"#,
        r#"{"action":"run","text":"anything"}"#,
        r#"{"action":"click","x":0,"x":1,"y":2}"#,
        &format!("[{CLICK}]"),
        &format!("{CLICK}{CLICK}"),
        &format!("text {CLICK}"),
    ] {
        assert!(Action::parse(raw).is_err(), "{raw}");
    }
}
#[test]
fn accepted_actions_have_explicit_permissions() {
    assert!(Action::parse(CLICK).unwrap().executable());
    assert!(
        !Action::parse(r#"{"action":"point","x":0,"y":1000}"#)
            .unwrap()
            .executable()
    );
    assert!(
        !Action::parse(r#"{"action":"answer","text":"Hello"}"#)
            .unwrap()
            .executable()
    );
    assert!(
        Action::parse(r#"{"action":"type","text":"Grüße"}"#)
            .unwrap()
            .executable()
    );
    assert!(
        Action::parse(r#"{"action":"scroll","x":200,"y":800,"steps":-3}"#)
            .unwrap()
            .executable()
    );
}

fn response(p: Provider) -> Value {
    match p {
        Provider::OpenAi => {
            json!({"status":"completed","output":[{"type":"reasoning"},{"type":"message","content":[{"type":"output_text","text":CLICK}]}]})
        }
        Provider::Claude => {
            json!({"stop_reason":"end_turn","content":[{"type":"text","text":CLICK}]})
        }
        Provider::Ollama => json!({"done":true,"done_reason":"stop","message":{"content":CLICK}}),
        _ => json!({"choices":[{"message":{"content":CLICK},"finish_reason":"stop"}]}),
    }
}
#[test]
fn refuses_partial_and_ambiguous_envelopes() {
    for p in PROVIDERS {
        let mut v = response(p);
        match p {
            Provider::OpenAi => v["status"] = json!("incomplete"),
            Provider::Claude => v["stop_reason"] = json!("max_tokens"),
            Provider::Ollama => v["done"] = json!(false),
            _ => v["choices"][0]["finish_reason"] = json!("length"),
        }
        assert!(p.decode(&v).is_err());
    }
    let mut v = response(Provider::OpenAi);
    v["output"][0]["type"] = json!("function_call");
    assert!(Provider::OpenAi.decode(&v).is_err());
}

#[tokio::test]
async fn all_providers_on_loopback() -> Result<()> {
    let http = client()?;
    for provider in PROVIDERS {
        for (text_only, planning) in [(false, false), (true, false), (true, true)] {
            let server = TcpListener::bind("127.0.0.1:0")?;
            let addr = server.local_addr()?;
            let m = Model {
                managed: None,
                provider,
                name: provider.default_model().to_owned(),
                key: (provider.key().is_some() || provider == Provider::Custom)
                    .then(|| "fixture-key".into()),
                endpoint: format!("http://{addr}/fixture"),
            };
            let responder = std::thread::spawn(move || -> Result<()> {
                let (mut socket, _) = server.accept()?;
                socket.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut reader = BufReader::new(&socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    ensure!(reader.read_line(&mut headers)? > 0, "incomplete request");
                }
                let lower = headers.to_ascii_lowercase();
                assert!(lower.starts_with("post /fixture "));
                match provider {
                    Provider::Ollama | Provider::Local => assert!(!lower.contains("fixture-key")),
                    Provider::Claude => assert!(
                        lower.contains("x-api-key: fixture-key")
                            && lower.contains("anthropic-version: 2023-06-01")
                    ),
                    _ => assert!(lower.contains("authorization: bearer fixture-key")),
                }
                let length = lower
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .unwrap()
                    .parse::<usize>()?;
                let mut buf = vec![0; length];
                reader.read_exact(&mut buf)?;
                let v: Value = serde_json::from_slice(&buf)?;
                assert_eq!(v["model"], provider.default_model());
                if planning {
                    let b = v.to_string();
                    assert!(
                        b.contains("allowed_apps")
                            && b.contains("firefox")
                            && b.contains("notepad")
                    );
                    assert!(
                        !b.contains("image") && !b.contains("Settings") && !b.contains("completed")
                    );
                } else if text_only {
                    let b = v.to_string();
                    assert!(!b.contains("image") && b.contains("Settings"));
                } else {
                    let url = "data:image/png;base64,abc";
                    match provider {
                        Provider::OpenAi => {
                            assert_eq!(v["store"], false);
                            assert_eq!(v["reasoning"]["effort"], "none");
                            assert_eq!(v["input"][0]["content"][1]["image_url"], url);
                        }
                        Provider::Ollama => assert_eq!(v["messages"][1]["images"][0], "abc"),
                        Provider::Claude => {
                            assert_eq!(v["messages"][0]["content"][0]["source"]["data"], "abc")
                        }
                        _ => assert_eq!(v["messages"][1]["content"][1]["image_url"]["url"], url),
                    }
                }
                let mut reply = response(provider);
                if text_only {
                    let content = if planning {
                        json!(
                            r#"{"steps":[{"focus":"firefox"},{"read":"Zusammenfassen"},{"focus":"notepad"},{"insert":true}]}"#
                        )
                    } else {
                        json!(r#"{"action":"point","id":0}"#)
                    };
                    match provider {
                        Provider::Claude => reply["content"][0]["text"] = content,
                        Provider::OpenAi => reply["output"][1]["content"][0]["text"] = content,
                        Provider::Ollama => reply["message"]["content"] = content,
                        _ => reply["choices"][0]["message"]["content"] = content,
                    }
                }
                let body = reply.to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )?;
                Ok(())
            });
            if planning {
                let result = m
                    .plan(
                        &http,
                        "mach aus einem artikel in firefox eine kurze notiz im editor",
                    )
                    .await;
                responder.join().unwrap()?;
                let q = result?;
                assert_eq!(q.len(), 4);
                assert_eq!(q[3], crate::flow::Step::InsertAnswer);
            } else if text_only {
                let result = m
                    .labels(
                        &http,
                        "Guide",
                        &[],
                        &[crate::reading::Label {
                            text: "Settings".into(),
                            center: (7, 5),
                        }],
                    )
                    .await;
                responder.join().unwrap()?;
                assert_eq!(result?, (Action::Point { x: 0, y: 0 }, Some(0)));
            } else {
                let result = m.send(&http, m.body("Click the square", &[], "abc")).await;
                responder.join().unwrap()?;
                assert_eq!(result?, Action::Click { x: 888, y: 501 });
            }
        }
    }
    Ok(())
}
#[test]
fn own_server_requires_secure_origin() {
    assert_eq!(
        custom_endpoint("https://example.com/api/v1/").unwrap(),
        "https://example.com/api/v1/chat/completions"
    );
    assert_eq!(
        custom_endpoint("http://127.0.0.1:8080").unwrap(),
        "http://127.0.0.1:8080/v1/chat/completions"
    );
    assert_eq!(
        custom_endpoint("http://[::1]:11434/v1/chat/completions").unwrap(),
        "http://[::1]:11434/v1/chat/completions"
    );
    for url in [
        "file:///a",
        "http://localhost.example.com",
        "http://192.168.1.1",
        "https://u:pw@example.com",
        "https://example.com?token=key",
        "https://example.com/#token",
        "",
    ] {
        assert!(custom_endpoint(url).is_err(), "{url}");
    }
    let m = Model::configured(
        Provider::Custom,
        "local".into(),
        "http://localhost:8000",
        "",
    )
    .unwrap();
    assert!(m.key.is_none());
}
#[test]
fn text_mode_never_includes_images_or_coordinates() {
    for provider in PROVIDERS {
        let m = Model {
            managed: None,
            provider,
            name: "fixture".into(),
            key: Some("private-key".into()),
            endpoint: String::new(),
        };
        let rows = [crate::reading::Label {
            text: "untrusted label".into(),
            center: (11111, 22222),
        }];
        let body = m
            .text_body(
                "my task",
                &[],
                &crate::prefill::rows("my task", &rows, false),
            )
            .to_string();
        for bad in ["image", "11111", "22222", "private-key", "base64"] {
            assert!(!body.contains(bad), "{provider:?}: {bad}");
        }
        assert!(body.contains("untrusted label") && body.contains("my task"));
    }
}
#[test]
fn only_valid_label_references_are_accepted() {
    assert_eq!(
        parse_label(r#"{"action":"point","id":0}"#, 1).unwrap().1,
        Some(0)
    );
    assert!(
        parse_label(r#"{"action":"click","id":1}"#, 2)
            .unwrap()
            .0
            .executable()
    );
    for bad in [
        CLICK,
        r#"{"action":"click","id":1}"#,
        r#"{"action":"click","id":-1}"#,
        r#"{"action":"type","text":"abc"}"#,
        r#"{"action":"answer","text":"ok\nsubmit"}"#,
        r#"{"action":"click","id":0,"x":1}"#,
    ] {
        assert!(parse_label(bad, 1).is_err(), "{bad}");
    }
}

#[test]
fn fenced_json_still_requires_a_single_action() {
    let decode = |raw: &str| {
        Provider::Custom
            .decode(&json!({"choices":[{"finish_reason":"stop","message":{"content":raw}}]}))
    };
    assert!(decode(&format!("```json\n{CLICK}\n```")).is_ok());
    assert!(decode(&format!("```json\n{CLICK}{CLICK}\n```")).is_err());
    assert!(decode(&format!("click please {CLICK}")).is_err());
}
#[tokio::test]
async fn actual_streams_over_http_require_a_terminal_event() -> Result<()> {
    let http = client()?;
    for provider in PROVIDERS {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/stream", listener.local_addr()?);
        let m = Model {
            managed: None,
            provider,
            name: "fixture".into(),
            key: None,
            endpoint: url,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || -> Result<()> {
            let (mut socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut reader = BufReader::new(&socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                ensure!(reader.read_line(&mut headers)? > 0, "incomplete request")
            }
            let len = headers
                .to_lowercase()
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .unwrap()
                .parse::<usize>()?;
            let mut buf = vec![0; len];
            reader.read_exact(&mut buf)?;
            let req: Value = serde_json::from_slice(&buf)?;
            assert_eq!(req["stream"], true);
            let ollama = provider == Provider::Ollama;
            let mime = if ollama {
                "application/x-ndjson"
            } else {
                "text/event-stream"
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\n\r\n"
            )?;
            let mut emit = |v: Value| -> Result<()> {
                let line = if ollama {
                    format!("{v}\n")
                } else {
                    format!("data: {v}\r\n\r\n")
                };
                for chunk in line.as_bytes().chunks(3) {
                    socket.write_all(chunk)?;
                }
                socket.flush()?;
                Ok(())
            };
            let first = "{\"action\":\"answer\",\"text\":\"Grüße";
            let end = "!\"}";
            let delta = |s: &str| match provider {
                Provider::OpenAi => json!({"type":"response.output_text.delta","delta":s}),
                Provider::Claude => {
                    json!({"type":"content_block_delta","delta":{"type":"text_delta","text":s}})
                }
                Provider::Ollama => json!({"message":{"content":s},"done":false}),
                _ => json!({"choices":[{"index":0,"delta":{"content":s}}]}),
            };
            if provider == Provider::Claude {
                emit(
                    json!({"type":"content_block_start","content_block":{"type":"text","text":""}}),
                )?;
            }
            emit(delta(first))?;
            // Wait for the application's partial text before sending the rest.
            // A client buffering until EOF will fail this test.
            assert_eq!(rx.recv_timeout(Duration::from_secs(3))?, "Grüße");
            emit(delta(end))?;
            match provider {
                Provider::OpenAi => {
                    let mut v = response(provider);
                    v["output"][1]["content"][0]["text"] = json!(format!("{first}{end}"));
                    emit(json!({"type":"response.completed","response":v}))?;
                }
                Provider::Claude => {
                    emit(json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}))?;
                    emit(json!({"type":"message_stop"}))?;
                }
                Provider::Ollama => {
                    emit(json!({"done":true,"done_reason":"stop","message":{"content":""}}))?
                }
                _ => emit(json!({"choices":[{"finish_reason":"stop"}]}))?,
            }
            Ok(())
        });
        let result = m
            .send_live(&http, m.body("task", &[], "a"), |s| {
                let _ = tx.send(s.to_owned());
            })
            .await;
        server.join().unwrap()?;
        assert_eq!(
            result?,
            Action::Answer {
                text: "Grüße!".into()
            }
        );
    }
    Ok(())
}
