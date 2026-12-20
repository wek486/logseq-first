//! `logseq-first --mcp-stdio`：给只支持 stdio 的 MCP 客户端（例如 Claude Desktop）用的转发器。
//!
//! 从标准输入一行读一条 JSON-RPC 消息，转发到应用里正在运行的 MCP 服务，再把回复一行一条写到标准输出。
//! 地址和令牌默认从应用数据目录的 mcp.json 读取，也可以用环境变量
//! LOGSEQ_FIRST_MCP_URL / LOGSEQ_FIRST_MCP_TOKEN 覆盖。它本身不碰数据库。
//! 应用没开时，第一次连不上会把应用启动起来再重试；令牌被重新生成后会自动读新令牌。

use super::{CONFIG_FILE, load_config};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::Mutex,
};

const IDENTIFIER: &str = "com.lenovo.logseq-first";

/// 和 Tauri 的 app_data_dir 一致的目录。
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        // 有的客户端启动子进程时只传少数环境变量，APPDATA 缺了就从用户目录推出来。
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("AppData").join("Roaming")))
            .map(|dir| dir.join(IDENTIFIER))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support").join(IDENTIFIER))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
            .map(|dir| dir.join(IDENTIFIER))
    }
}

fn endpoint_from_config() -> (String, String) {
    let config = data_dir()
        .filter(|dir| dir.join(CONFIG_FILE).is_file())
        .map(|dir| load_config(&dir))
        .unwrap_or_default();
    let url = std::env::var("LOGSEQ_FIRST_MCP_URL").unwrap_or_else(|_| format!("http://127.0.0.1:{}/mcp", config.port));
    let token = std::env::var("LOGSEQ_FIRST_MCP_TOKEN").unwrap_or(config.token);
    (url, token)
}

fn error_reply(id: &Value, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": message } })
}

/// 从 SSE 正文里取出每个 data 事件。
pub fn sse_messages(body: &str) -> Vec<String> {
    let mut messages = Vec::new();
    let mut data = String::new();
    for line in body.lines().chain(std::iter::once("")) {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if !data.is_empty() {
                messages.push(std::mem::take(&mut data));
            }
        } else if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    messages.into_iter().filter(|message| !message.trim().is_empty()).collect()
}

/// 转发器共用的连接状态。
struct Link {
    client: reqwest::Client,
    endpoint: std::sync::Mutex<(String, String)>,
    launched: AtomicBool,
}

impl Link {
    fn endpoint(&self) -> (String, String) {
        self.endpoint.lock().map(|endpoint| endpoint.clone()).unwrap_or_default()
    }

    fn reload(&self) {
        if let Ok(mut endpoint) = self.endpoint.lock() {
            *endpoint = endpoint_from_config();
        }
    }

    /// 应用没开时把它启动起来（每个转发器只试一次）。MCP 服务在设置里关着时不启动。
    fn launch_app(&self) -> bool {
        let enabled = data_dir().is_some_and(|dir| dir.join(CONFIG_FILE).is_file() && load_config(&dir).enabled);
        if !enabled {
            return false;
        }
        if self.launched.swap(true, Ordering::SeqCst) {
            return true;
        }
        std::env::current_exe().is_ok_and(|exe| spawn_detached(&exe))
    }

    async fn send(&self, line: &str) -> Result<reqwest::Response, reqwest::Error> {
        let (url, token) = self.endpoint();
        self.client
            .post(url)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .body(line.to_owned())
            .send()
            .await
    }
}

/// 以独立进程启动应用，不继承客户端的标准输入输出，客户端退出时也不跟着退出。
fn spawn_detached(exe: &std::path::Path) -> bool {
    use std::process::{Command, Stdio};
    let mut command = Command::new(exe);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        if command.spawn().is_ok() {
            return true;
        }
        // 客户端的作业对象不允许脱离时，退回普通的独立进程。
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn().is_ok()
}

async fn forward(link: &Link, line: &str) -> Vec<String> {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(_) => return vec![json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "无法解析的 JSON" } }).to_string()],
    };
    let id = message.get("id").cloned();
    let fail = |text: &str| id.as_ref().map(|id| vec![error_reply(id, text).to_string()]).unwrap_or_default();
    let mut response = link.send(line).await;
    if response.as_ref().is_err_and(reqwest::Error::is_connect) {
        if !link.launch_app() {
            return fail("连不上 logseq-first：请打开应用，并在「AI → 设置 → MCP 服务」里开启");
        }
        // 等应用启动（最多 30 秒）。
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            link.reload();
            response = link.send(line).await;
            if !response.as_ref().is_err_and(reqwest::Error::is_connect) {
                break;
            }
        }
    }
    if response.as_ref().is_ok_and(|response| response.status() == reqwest::StatusCode::UNAUTHORIZED) {
        // 令牌可能刚被重新生成：重新读一次配置再试。
        link.reload();
        response = link.send(line).await;
    }
    let response = match response {
        Ok(response) => response,
        Err(error) if error.is_connect() => return fail("logseq-first 没有响应：请确认应用已打开，并在「AI → 设置 → MCP 服务」里开启"),
        Err(_) => return fail("和 logseq-first 的连接中断了，请重试"),
    };
    let status = response.status();
    let sse = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));
    let body = response.text().await.unwrap_or_default();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return fail("logseq-first 拒绝了令牌，请重启客户端");
    }
    if !status.is_success() && body.trim().is_empty() {
        return fail(&format!("logseq-first 返回 HTTP {}", status.as_u16()));
    }
    if body.trim().is_empty() {
        return Vec::new();
    }
    if sse {
        return sse_messages(&body);
    }
    match serde_json::from_str::<Value>(&body) {
        Ok(Value::Array(items)) => items.into_iter().map(|item| item.to_string()).collect(),
        Ok(value) => vec![value.to_string()],
        Err(_) => fail(&format!("logseq-first 返回了无法解析的内容（HTTP {}）", status.as_u16())),
    }
}

/// 运行转发器，直到标准输入关闭。返回进程退出码。
pub fn run() -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("无法启动转发器：{error}");
            return 1;
        }
    };
    runtime.block_on(async {
        let client = match reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(120)).build() {
            Ok(client) => client,
            Err(error) => {
                eprintln!("无法创建连接：{error}");
                return 1;
            }
        };
        let link = Arc::new(Link { client, endpoint: std::sync::Mutex::new(endpoint_from_config()), launched: AtomicBool::new(false) });
        let stdout = Arc::new(Mutex::new(tokio::io::stdout()));
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        let mut tasks = Vec::new();
        while let Ok(Some(line)) = lines.next_line().await {
            if line.trim().is_empty() {
                continue;
            }
            let (link, stdout) = (link.clone(), stdout.clone());
            tasks.push(tokio::spawn(async move {
                let replies = forward(&link, &line).await;
                let mut stdout = stdout.lock().await;
                for reply in replies {
                    let _ = stdout.write_all(reply.as_bytes()).await;
                    let _ = stdout.write_all(b"\n").await;
                }
                let _ = stdout.flush().await;
            }));
        }
        for task in tasks {
            let _ = task.await;
        }
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_bodies_split_into_messages() {
        let body = "event: message\ndata: {\"a\":1}\n\n: comment\ndata: {\"b\":\ndata: 2}\n\ndata:\n\n";
        assert_eq!(sse_messages(body), vec!["{\"a\":1}", "{\"b\":\n2}"]);
        assert_eq!(sse_messages("data: {\"c\":3}"), vec!["{\"c\":3}"]);
    }
}
