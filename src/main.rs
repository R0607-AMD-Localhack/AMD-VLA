mod client;

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse},
    routing::{get, post},
};
use client::{Command, Services, parse};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env,
    io::Write,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Run {
    id: u64,
    task: String,
    status: String,
    step: usize,
    events: Vec<Value>,
    frames: Vec<Bytes>,
    active: Option<CancellationToken>,
    shutting_down: bool,
}

struct App {
    services: Services,
    run: Mutex<Run>,
    max_steps: usize,
}

type Shared = Arc<App>;

impl Run {
    fn log(&mut self, step: usize, stage: &str, detail: Value) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let event =
            json!({"run": self.id, "time": time, "step": step, "stage": stage, "detail": detail});
        let _ = writeln!(std::io::stdout().lock(), "{event}");
        self.events.push(event);
    }
}

impl App {
    fn log(&self, step: usize, stage: &str, detail: Value) {
        self.run.lock().unwrap().log(step, stage, detail);
    }

    async fn dispatch(&self, step: usize, path: &str, body: &Value) -> Result<Value> {
        self.log(
            step,
            "Robot request",
            json!({"path":format!("/{path}"),"body":body}),
        );
        let reply = self
            .services
            .command(path, body)
            .await
            .with_context(|| format!("POST /{path}"))?;
        self.log(
            step,
            "Robot reply",
            json!({"path":format!("/{path}"),"body":reply}),
        );
        Ok(reply)
    }

    async fn pulse(
        &self,
        step: usize,
        command: &Command,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Ok(());
        }
        if !self.services.direct() {
            let (path, body) = command.request();
            self.dispatch(step, path, &body).await?;
            return Ok(());
        }
        let (left, right, gripper, seconds) = match *command {
            Command::Grab {} => (0.0, 0.0, 0.6, 1.2),
            Command::Open {} => (0.0, 0.0, -0.6, 1.2),
            Command::Drive {
                left,
                right,
                seconds,
            } => (left, right, 0.0, seconds),
            Command::Stop {} => anyhow::bail!("stop has no pulse"),
        };
        let target = json!({"left":left, "right":right, "arm":0.0, "gripper":gripper});
        let deadline = tokio::time::Instant::now() + Duration::from_secs_f64(seconds);
        while !cancel.is_cancelled() && tokio::time::Instant::now() < deadline {
            let sent = tokio::time::Instant::now();
            self.dispatch(step, "drive", &target).await?;
            let wake = deadline.min(sent + Duration::from_millis(100));
            tokio::select! {
                _ = cancel.cancelled() => return Ok(()),
                _ = tokio::time::sleep_until(wake) => {}
            }
            ensure!(
                sent.elapsed() < Duration::from_millis(500),
                "motor acknowledgement or renewal delayed; discarding decision"
            );
        }
        self.dispatch(step, "stop", &Value::Null).await?;
        Ok(())
    }

    async fn drive_loop(&self, task: &str, cancel: &CancellationToken) -> Result<&'static str> {
        let mut previous = Value::Null;
        for step in 1..=self.max_steps {
            self.run.lock().unwrap().step = step;
            let observe = async {
                self.log(
                    step,
                    "Camera request",
                    json!(format!("GET /{}", self.services.camera_path())),
                );
                let frame = self.services.frame().await.context("camera capture")?;
                self.run.lock().unwrap().frames.push(frame.clone());
                self.log(step, "Frame received", json!({"bytes":frame.len()}));
                self.log(
                    step,
                    "Inference",
                    json!({"model":self.services.model,"task":task}),
                );
                let reply = self
                    .services
                    .decide(task, &frame, &previous)
                    .await
                    .context("Lemonade inference")?;
                self.log(step, "Model reply", json!(reply));
                parse(&reply)
            };
            let decision = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok("Stopped"),
                result = observe => result?,
            };
            self.log(step, "Observation", json!(decision.observation));
            self.log(step, "Selected command", json!(decision.command));
            if matches!(decision.command, Command::Stop {}) {
                return Ok("Model stopped");
            }
            if cancel.is_cancelled() {
                return Ok("Stopped");
            }
            let empty = json!({});
            let motion = self.pulse(step, &decision.command, cancel);
            tokio::pin!(motion);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    // Interrupt a pulse now, then drain the outstanding request before the final stop.
                    let (stop, reply) = tokio::join!(self.dispatch(step,"stop",&empty), motion);
                    stop?;
                    reply?;
                    return Ok("Stopped");
                }
                result = &mut motion => { result?; }
            }
            previous = json!(decision.command);
            if matches!(decision.command, Command::Grab {}) {
                return Ok("Grab acknowledged");
            }
            tokio::select! {
                _ = cancel.cancelled() => return Ok("Stopped"),
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
        Ok("Step limit reached")
    }

    async fn execute(&self, task: String, cancel: CancellationToken) {
        self.log(0, "Run started", json!(task));
        let result = self.drive_loop(&task, &cancel).await;
        let step = self.run.lock().unwrap().step;
        let mut status = match result {
            Ok(status) => status,
            Err(error) => {
                self.log(step, "Error", json!(format!("{error:#}")));
                "Failed"
            }
        };
        let empty = json!({});
        if let Err(error) = self.dispatch(step, "stop", &empty).await {
            self.log(
                step,
                "Error",
                json!(format!("Final stop unconfirmed: {error:#}")),
            );
            status = "Stop unconfirmed";
        }
        self.log(0, "Run ended", json!(status));
        let mut run = self.run.lock().unwrap();
        run.status = status.into();
        run.active = None;
    }
}

#[derive(Deserialize)]
struct Start {
    task: String,
}

async fn start(
    State(app): State<Shared>,
    Json(input): Json<Start>,
) -> Result<StatusCode, (StatusCode, &'static str)> {
    let task = input.task.trim().to_owned();
    if task.is_empty() || task.len() > 1024 {
        return Err((StatusCode::BAD_REQUEST, "Enter a task of 1–1024 bytes."));
    }
    let mut run = app.run.lock().unwrap();
    if run.active.is_some() || run.shutting_down {
        return Err((StatusCode::CONFLICT, "Controller is busy."));
    }
    let cancel = CancellationToken::new();
    *run = Run {
        id: run.id + 1,
        task: task.clone(),
        status: "Running".into(),
        active: Some(cancel.clone()),
        ..Run::default()
    };
    drop(run);
    tokio::spawn(async move { app.execute(task, cancel).await });
    Ok(StatusCode::ACCEPTED)
}

async fn stop(State(app): State<Shared>, Json(_): Json<Value>) -> StatusCode {
    let mut run = app.run.lock().unwrap();
    if let Some(cancel) = &run.active {
        cancel.cancel();
        if run.status != "Stopping" {
            run.status = "Stopping".into();
            let step = run.step;
            run.log(step, "Operator stop", json!("Stop run requested"));
        }
    }
    StatusCode::ACCEPTED
}

async fn state(State(app): State<Shared>) -> Json<Value> {
    let run = app.run.lock().unwrap();
    Json(
        json!({"id":run.id,"active":run.active.is_some(),"status":run.status,"task":run.task,"frames":run.frames.len(),"events":run.events,"model":app.services.model,"max_steps":app.max_steps}),
    )
}

async fn frame(
    State(app): State<Shared>,
    Path((id, step)): Path<(u64, usize)>,
) -> impl IntoResponse {
    let run = app.run.lock().unwrap();
    if run.id == id
        && let Some(data) = step.checked_sub(1).and_then(|i| run.frames.get(i))
    {
        return (
            [
                ("content-type", "image/jpeg"),
                ("cache-control", "no-store"),
            ],
            data.clone(),
        )
            .into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

fn setting(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.into())
}

async fn shutdown(app: Shared) {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await.expect("Ctrl-C handler");
    {
        let mut run = app.run.lock().unwrap();
        run.shutting_down = true;
        if let Some(cancel) = &run.active {
            cancel.cancel();
        }
    }
    while app.run.lock().unwrap().active.is_some() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let max_steps = setting("MAX_LOOKS", "8")
        .parse()
        .context("MAX_LOOKS must be an integer")?;
    ensure!((1..=64).contains(&max_steps), "MAX_LOOKS must be 1–64");
    let app = Arc::new(App {
        services: Services::new(
            setting("ROBOT", "http://jetson:8081"),
            setting("LEMONADE", "http://127.0.0.1:13305/api/v1"),
            setting("LEMONADE_MODEL", "Gemma-4-E2B-it-GGUF"),
        )?,
        max_steps,
        run: Mutex::new(Run {
            status: "Idle".into(),
            ..Run::default()
        }),
    });
    let router = Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../static/index.html")) }),
        )
        .route("/api/state", get(state))
        .route("/api/frames/{id}/{step}", get(frame))
        .route("/api/start", post(start))
        .route("/api/stop", post(stop))
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind(setting("BIND", "127.0.0.1:8080")).await?;
    eprintln!("Dashboard at http://{}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown(app))
        .await?;
    Ok(())
}
