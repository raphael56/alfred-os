use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query,
    },
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

#[derive(Deserialize)]
pub struct TerminalQuery {
    pub host: String,
    pub user: String,
}

pub async fn ws_terminal(
    ws: WebSocketUpgrade,
    Query(q): Query<TerminalQuery>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ssh_session(socket, q.host, q.user))
}

async fn handle_ssh_session(ws: WebSocket, host: String, user: String) {
    let mut child = match Command::new("ssh")
        .args([
            "-F", "/dev/null",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "ConnectTimeout=10",
            "-o", "ServerAliveInterval=30",
            "-i", "/root/.ssh/server-ia-raspberrypi",
            "-tt",
            "-l", &user,
            &host,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let (mut sink, _) = ws.split();
            let msg = format!("\r\nSSH launch error: {}\r\n", e);
            let _ = sink.send(Message::Binary(msg.into_bytes())).await;
            return;
        }
    };

    let ssh_stdin = child.stdin.take().unwrap();
    let ssh_stdout = child.stdout.take().unwrap();
    let ssh_stderr = child.stderr.take().unwrap();

    let (ws_sink, ws_stream) = ws.split();

    let ws_sink = std::sync::Arc::new(tokio::sync::Mutex::new(ws_sink));
    let ws_sink2 = ws_sink.clone();

    // Task 1: SSH stdout → WebSocket
    let t_stdout = tokio::spawn(async move {
        let mut buf = vec![0u8; 8192];
        let mut reader = ssh_stdout;
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut sink = ws_sink.lock().await;
                    if sink.send(Message::Binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Task 2: SSH stderr → WebSocket
    let t_stderr = tokio::spawn(async move {
        let mut buf = vec![0u8; 1024];
        let mut reader = ssh_stderr;
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut sink = ws_sink2.lock().await;
                    if sink.send(Message::Binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Task 3 (current): WebSocket → SSH stdin
    let mut ws_stream = ws_stream;
    let mut stdin = ssh_stdin;
    loop {
        match ws_stream.next().await {
            Some(Ok(Message::Binary(data))) => {
                if stdin.write_all(&data).await.is_err()
                    || stdin.flush().await.is_err()
                {
                    break;
                }
            }
            Some(Ok(Message::Text(text))) => {
                if stdin.write_all(text.as_bytes()).await.is_err()
                    || stdin.flush().await.is_err()
                {
                    break;
                }
            }
            Some(Ok(Message::Close(_))) | None => break,
            _ => {}
        }
    }

    t_stdout.abort();
    t_stderr.abort();
    let _ = child.kill().await;
}
