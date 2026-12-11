// Exercise the notebook process across real HTTP sockets without commanding hardware.
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Client;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

const FRAME: &[u8] = include_bytes!("fixtures/frame.jpg");

#[derive(Default)]
struct Fixture {
    commands: Mutex<Vec<(String, Value)>>,
    calls: Mutex<Vec<Value>>,
    slow: Notify,
    pulse_stopped: Notify,
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn scenario(direct: bool, mode: &'static str) {
    let mock = Arc::new(Fixture::default());
    let prefix = if direct { "/api/v1" } else { "" };
    let camera_path = if direct {
        "/api/v1/camera/left"
    } else {
        "/frame"
    };
    let model = move |State(f): State<Arc<Fixture>>, Json(payload): Json<Value>| async move {
        let count = {
            let mut calls = f.calls.lock().unwrap();
            calls.push(payload);
            calls.len()
        };
        if mode == "cancel" {
            f.slow.notify_one();
            tokio::time::sleep(Duration::from_secs(8)).await;
        }
        let cmd = if count > 1 {
            json!({"action":"stop"})
        } else {
            let power = if mode == "invalid" { 9.0 } else { 0.6 };
            json!({"action":"drive", "left":power, "right":0.55, "seconds":0.24})
        };
        let content = json!({"observation":"Cup ahead", "command":cmd}).to_string();
        Json(json!({"choices":[{"message":{"content":content}}]}))
    };
    let mut server = Router::new()
        .route(
            camera_path,
            get(|| async { ([("content-type", "image/jpeg")], FRAME) }),
        )
        .route("/v1/chat/completions", post(model));
    for path in ["drive", "stop"] {
        server = server.route(
            &format!("{prefix}/{path}"),
            post(
                move |State(f): State<Arc<Fixture>>, body: axum::body::Bytes| async move {
                    let data = if body.is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_slice(&body).unwrap()
                    };
                    f.commands.lock().unwrap().push((path.into(), data));
                    if mode == "interrupt" {
                        if path == "drive" {
                            f.slow.notify_one();
                            f.pulse_stopped.notified().await;
                        } else {
                            f.pulse_stopped.notify_one();
                        }
                    }
                    if direct {
                        (StatusCode::ACCEPTED, Json(json!({"status":"accepted"})))
                    } else {
                        (StatusCode::OK, Json(json!({"ok":true})))
                    }
                },
            ),
        );
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream = format!("http://{}", listener.local_addr().unwrap());
    let server = server.with_state(mock.clone());
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let mut child = Process(
        Command::new(env!("CARGO_BIN_EXE_amd-vla"))
            .env("BIND", "127.0.0.1:0")
            .env("ROBOT", format!("{upstream}{prefix}"))
            .env("MAX_LOOKS", "3")
            .env("LEMONADE", format!("{upstream}/api/v1"))
            .env("LEMONADE_MODEL", "fixture")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(child.0.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = line.trim().strip_prefix("Dashboard at ").unwrap();
    let http = Client::new();
    let start = || {
        http.post(format!("{url}/api/start"))
            .json(&json!({"task":"Grab the cup."}))
            .send()
    };
    assert_eq!(start().await.unwrap().status(), 202);
    if matches!(mode, "cancel" | "interrupt") {
        tokio::time::timeout(Duration::from_secs(3), mock.slow.notified())
            .await
            .unwrap();
        assert_eq!(start().await.unwrap().status(), 409);
        assert_eq!(
            http.post(format!("{url}/api/stop"))
                .json(&json!({}))
                .send()
                .await
                .unwrap()
                .status(),
            202
        );
    }
    let state = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let s: Value = http
                .get(format!("{url}/api/state"))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if s["active"] == false {
                break s;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        http.get(format!("{url}/api/frames/1/1"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        FRAME
    );
    let calls = mock.calls.lock().unwrap();
    assert_eq!(
        calls[0]["messages"][1]["content"][1]["image_url"]["url"],
        format!("data:image/jpeg;base64,{}", STANDARD.encode(FRAME))
    );
    let commands = mock.commands.lock().unwrap();
    assert_eq!(commands.last().unwrap().0, "stop");
    match mode {
        "cancel" => {
            assert_eq!(state["status"], "Stopped");
            assert_eq!(commands.len(), 1);
        }
        "interrupt" => {
            assert_eq!(state["status"], "Stopped");
            assert_eq!(
                commands.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
                ["drive", "stop", "stop"]
            );
        }
        "invalid" => {
            assert_eq!(state["status"], "Failed");
            assert_eq!(commands.len(), 1);
        }
        _ => {
            assert_eq!(state["status"], "Model stopped");
            assert_eq!(calls.len(), 2);
            assert_eq!(commands[0].0, "drive");
            if direct {
                assert!(commands.iter().filter(|(p, _)| p == "drive").count() >= 2);
                assert_eq!(
                    commands[0].1,
                    json!({"left":0.6,"right":0.55,"arm":0.0,"gripper":0.0})
                );
                assert!(commands.last().unwrap().1.is_null());
            } else {
                assert_eq!(
                    commands[0].1,
                    json!({"left":0.6,"right":0.55,"seconds":0.24})
                );
            }
            for stage in [
                "Frame received",
                "Model reply",
                "Observation",
                "Selected command",
                "Robot request",
                "Robot reply",
                "Run ended",
            ] {
                assert!(
                    state["events"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e["stage"] == stage)
                );
            }
        }
    }
}

#[tokio::test]
async fn timed_robot_loop() {
    scenario(false, "run").await
}
#[tokio::test]
async fn leased_robot_loop() {
    scenario(true, "run").await
}
#[tokio::test]
async fn reject_invalid_power() {
    scenario(false, "invalid").await
}
#[tokio::test]
async fn stop_during_inference() {
    scenario(false, "cancel").await
}

#[tokio::test]
async fn interrupt_pending_pulse() {
    scenario(false, "interrupt").await
}
