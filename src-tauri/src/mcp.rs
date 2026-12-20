//! 应用内的 MCP 服务：让 Claude Desktop、Claude Code、Cursor 等外部 AI 客户端读写笔记。
//!
//! 服务跑在应用进程里，只监听 127.0.0.1，每个请求都要带 `Authorization: Bearer <令牌>`。
//! 所有读写都走 `notes::tools`，和应用自己共用一个数据库写入者，写完通知界面刷新。
//! 只支持 stdio 的客户端用 `logseq-first --mcp-stdio`（见 `stdio.rs`）转发过来。

pub mod install;
pub mod stdio;

use crate::notes::{
    Database, search,
    tools::{self, Access, NewTask, TaskFilter, Written},
};
use axum::{
    extract::{Request, State as AxumState},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, String>;

pub const DEFAULT_PORT: u16 = 33417;
pub const CONFIG_FILE: &str = "mcp.json";
/// 写入后发给前端的事件，带上改动过的页面 id。
pub const CHANGED_EVENT: &str = "notes-changed";
const INSTRUCTIONS: &str = include_str!("mcp/instructions.md");

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct McpConfig {
    pub enabled: bool,
    pub port: u16,
    pub access: Access,
    pub token: String,
    pub private_tag: String,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_PORT, access: Access::Append, token: String::new(), private_tag: "私密".into() }
    }
}

pub fn new_token() -> String {
    let mut bytes = [0u8; 24];
    if getrandom::fill(&mut bytes).is_err() {
        // 极少见：系统随机数不可用时退回时间和进程号，仍然只在本机使用。
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        bytes[..16].copy_from_slice(&(seed ^ u128::from(std::process::id())).to_le_bytes());
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 读取配置；没有或损坏时用默认值并补一个新令牌。
pub fn load_config(dir: &Path) -> McpConfig {
    let mut config: McpConfig = std::fs::read_to_string(dir.join(CONFIG_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    if config.token.len() < 32 {
        config.token = new_token();
        let _ = save_config(dir, &config);
    }
    if config.port < 1024 {
        config.port = DEFAULT_PORT;
    }
    config
}

fn save_config(dir: &Path, config: &McpConfig) -> Result<()> {
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(CONFIG_FILE), text).map_err(|e| format!("无法保存 MCP 设置：{e}"))
}

/// 命令行接入客户端时打开 MCP 服务（应用开着时会察觉配置变化并自动启动服务）。
pub fn enable_in_config() -> Result<()> {
    let dir = stdio::data_dir().ok_or("找不到应用数据目录")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
    let mut config = load_config(&dir);
    if !config.enabled {
        config.enabled = true;
        save_config(&dir, &config)?;
    }
    Ok(())
}

fn config_mtime(dir: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(dir.join(CONFIG_FILE)).and_then(|meta| meta.modified()).ok()
}

/// 本机时区的今天，YYYY-MM-DD。
pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

// ---------------- 工具定义 ----------------

struct ToolSpec {
    name: &'static str,
    access: Access,
    description: &'static str,
    schema: fn() -> Value,
}

fn day_schema(description: &str) -> Value {
    json!({ "type": "string", "pattern": "^\\d{4}-\\d{2}-\\d{2}$", "description": description })
}

const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "search_notes",
        access: Access::Read,
        description: "搜索页面名和块内容（不区分大小写的子串匹配），每次最多 30 条。写入前先用 scope=page 查已有页面名，避免造出重复页面。",
        schema: || json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "要找的文字" },
                "scope": { "type": "string", "enum": ["all", "page", "block", "task", "card", "video"], "default": "all" },
                "offset": { "type": "integer", "minimum": 0, "default": 0, "description": "翻页，结果里 more=true 时加 30" }
            },
            "required": ["query"]
        }),
    },
    ToolSpec {
        name: "read_page",
        access: Access::Read,
        description: "读取一个页面的全部块，返回缩进列表，每块前的 [数字] 是块 id。",
        schema: || json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "页面名（不区分大小写）" },
                "page_id": { "type": "integer" }
            }
        }),
    },
    ToolSpec {
        name: "read_journal",
        access: Access::Read,
        description: "读取某天的日志页，默认今天。",
        schema: || json!({ "type": "object", "properties": { "day": day_schema("YYYY-MM-DD，默认今天") } }),
    },
    ToolSpec {
        name: "list_tasks",
        access: Access::Read,
        description: "列出任务（TODO / DOING / DONE），含计划日期、截止日期、进度和子任务完成数。可以按标签筛选，例如 tag=目标。",
        schema: || json!({
            "type": "object",
            "properties": {
                "status": { "type": "string", "enum": ["open", "done", "all"], "default": "open" },
                "tag": { "type": "string", "description": "只要带这个标签（#标签 或 [[标签]]）的任务，不带 #" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
            }
        }),
    },
    ToolSpec {
        name: "append_to_journal",
        access: Access::Append,
        description: "把一段大纲追加到某天日志末尾（默认今天）。markdown 用 `- ` 列表，子项缩进两个空格；[[页面]] 和 #标签 会自动建立反向链接。只在用户要求记录时使用。",
        schema: || json!({
            "type": "object",
            "properties": {
                "markdown": { "type": "string", "description": "缩进的 Markdown 列表" },
                "day": day_schema("YYYY-MM-DD，默认今天")
            },
            "required": ["markdown"]
        }),
    },
    ToolSpec {
        name: "insert_blocks",
        access: Access::Append,
        description: "把一段大纲写进指定页面：默认放在页面末尾；给 after_block_id 时接在那个块后面，给 parent_block_id 时放到那个块的子块末尾。页面不存在时要把 create_page 设为 true 才会新建。",
        schema: || json!({
            "type": "object",
            "properties": {
                "page": { "type": "string", "description": "页面名，优先用 search_notes 查到的已有名字" },
                "markdown": { "type": "string", "description": "缩进的 Markdown 列表" },
                "after_block_id": { "type": "integer" },
                "parent_block_id": { "type": "integer" },
                "create_page": { "type": "boolean", "default": false }
            },
            "required": ["page", "markdown"]
        }),
    },
    ToolSpec {
        name: "create_tasks",
        access: Access::Append,
        description: "建一批待办（自动加 TODO），可以带计划日期和截止日期。默认写进今天日志；给 page 时写到那一页（页面要已存在），给 parent_block_id 时作为那个块的子任务。",
        schema: || json!({
            "type": "object",
            "properties": {
                "tasks": {
                    "type": "array", "minItems": 1, "maxItems": 50,
                    "items": {
                        "type": "object",
                        "properties": {
                            "text": { "type": "string" },
                            "scheduled": day_schema("计划日期"),
                            "deadline": day_schema("截止日期")
                        },
                        "required": ["text"]
                    }
                },
                "page": { "type": "string" },
                "parent_block_id": { "type": "integer" }
            },
            "required": ["tasks"]
        }),
    },
    ToolSpec {
        name: "set_task_dates",
        access: Access::Modify,
        description: "修改已有任务的计划日期和截止日期（传 null 清除）。",
        schema: || json!({
            "type": "object",
            "properties": {
                "block_id": { "type": "integer" },
                "scheduled": { "type": ["string", "null"] },
                "deadline": { "type": ["string", "null"] }
            },
            "required": ["block_id"]
        }),
    },
    ToolSpec {
        name: "update_block",
        access: Access::Modify,
        description: "改写一个已有块的内容（例如把 TODO 改成 DONE）。应用会保留页面历史版本，可以在应用里恢复。",
        schema: || json!({
            "type": "object",
            "properties": { "block_id": { "type": "integer" }, "content": { "type": "string" } },
            "required": ["block_id", "content"]
        }),
    },
];

pub fn tool_names(access: Access) -> Vec<&'static str> {
    TOOLS.iter().filter(|tool| tool.access <= access).map(|tool| tool.name).collect()
}

fn tool_list(access: Access) -> Vec<Tool> {
    TOOLS
        .iter()
        .filter(|tool| tool.access <= access)
        .map(|tool| {
            let schema = match (tool.schema)() {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            let annotations = ToolAnnotations::new()
                .read_only(tool.access == Access::Read)
                .destructive(tool.access == Access::Modify)
                .open_world(false);
            Tool::new(tool.name, tool.description, Arc::new(schema)).annotate(annotations)
        })
        .collect()
}

// ---------------- 工具执行 ----------------

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
    #[serde(default)]
    scope: Option<search::Scope>,
    #[serde(default)]
    offset: u32,
}
#[derive(Deserialize)]
struct ReadArgs {
    title: Option<String>,
    page_id: Option<i64>,
}
#[derive(Deserialize)]
struct DayArgs {
    day: Option<String>,
}
#[derive(Deserialize)]
struct TaskListArgs {
    #[serde(default)]
    status: TaskFilter,
    tag: Option<String>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct JournalArgs {
    markdown: String,
    day: Option<String>,
}
#[derive(Deserialize)]
struct InsertArgs {
    page: String,
    markdown: String,
    after_block_id: Option<i64>,
    parent_block_id: Option<i64>,
    #[serde(default)]
    create_page: bool,
}
#[derive(Deserialize)]
struct TasksArgs {
    tasks: Vec<NewTask>,
    page: Option<String>,
    parent_block_id: Option<i64>,
}
#[derive(Deserialize)]
struct DatesArgs {
    block_id: i64,
    scheduled: Option<String>,
    deadline: Option<String>,
}
#[derive(Deserialize)]
struct UpdateArgs {
    block_id: i64,
    content: String,
}

fn args<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|error| format!("参数不对：{error}"))
}

enum Outcome {
    Read(Value),
    Wrote(Written),
}

/// 执行一个工具。只用同步的数据库调用，由调用方放进阻塞线程。
pub fn run_tool(database: &Database, name: &str, arguments: Value, access: Access, tag: &str) -> Result<(Value, Vec<i64>)> {
    let spec = TOOLS.iter().find(|tool| tool.name == name).ok_or_else(|| format!("没有工具 {name}"))?;
    if spec.access > access {
        return Err(format!("当前权限不允许 {name}，可以在应用的 AI 设置里调整 MCP 权限"));
    }
    let today = today();
    let outcome = match name {
        "search_notes" => {
            let a: SearchArgs = args(arguments)?;
            Outcome::Read(tools::search_notes(&database.open()?, &a.query, a.scope.unwrap_or(search::Scope::All), a.offset, tag)?)
        }
        "read_page" => {
            let a: ReadArgs = args(arguments)?;
            Outcome::Read(tools::read_page(&database.open()?, a.title.as_deref(), a.page_id, tag)?)
        }
        "read_journal" => {
            let a: DayArgs = args(arguments)?;
            Outcome::Read(tools::read_journal(&database.open()?, a.day.as_deref().unwrap_or(&today), tag)?)
        }
        "list_tasks" => {
            let a: TaskListArgs = args(arguments)?;
            let tag_filter = a.tag.as_deref().map(|tag| tag.trim().trim_start_matches('#')).filter(|tag| !tag.is_empty());
            Outcome::Read(tools::list_tasks(&database.open()?, a.status, tag_filter, a.limit.unwrap_or(50).clamp(1, 200), tag)?)
        }
        "append_to_journal" => {
            let a: JournalArgs = args(arguments)?;
            let day = a.day.unwrap_or_else(|| today.clone());
            let db = database.edit()?;
            let journal = crate::notes::ensure_journal(&db, &day)?;
            Outcome::Wrote(db.transaction(|| tools::append_to_journal(&db, &journal, &a.markdown, &today))?)
        }
        "insert_blocks" => {
            let a: InsertArgs = args(arguments)?;
            let db = database.edit()?;
            Outcome::Wrote(db.transaction(|| {
                tools::insert_blocks(&db, &a.page, &a.markdown, a.after_block_id, a.parent_block_id, a.create_page, &today, tag)
            })?)
        }
        "create_tasks" => {
            let a: TasksArgs = args(arguments)?;
            let db = database.edit()?;
            let page_id = match a.page.as_deref().map(str::trim).filter(|page| !page.is_empty()) {
                Some(title) => tools::read_page(&db, Some(title), None, tag)?["page_id"].as_i64().ok_or("页面不存在")?,
                None => crate::notes::ensure_journal(&db, &today)?.id(),
            };
            Outcome::Wrote(db.transaction(|| tools::create_tasks(&db, page_id, a.parent_block_id, &a.tasks, &today))?)
        }
        "set_task_dates" => {
            let a: DatesArgs = args(arguments)?;
            let db = database.edit()?;
            Outcome::Wrote(db.transaction(|| tools::set_task_dates(&db, a.block_id, a.scheduled.as_deref(), a.deadline.as_deref(), tag))?)
        }
        "update_block" => {
            let a: UpdateArgs = args(arguments)?;
            let db = database.edit()?;
            Outcome::Wrote(db.transaction(|| tools::update_block(&db, a.block_id, &a.content, &today, tag))?)
        }
        _ => return Err(format!("没有工具 {name}")),
    };
    Ok(match outcome {
        Outcome::Read(value) => (value, Vec::new()),
        Outcome::Wrote(written) => (written.value, written.pages),
    })
}

#[derive(Clone)]
struct NotesServer {
    app: AppHandle,
    access: Access,
    tag: String,
}

impl ServerHandler for NotesServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("logseq-first", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tool_list(self.access)))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let app = self.app.clone();
        let (access, tag) = (self.access, self.tag.clone());
        let name = request.name.to_string();
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let result = tauri::async_runtime::spawn_blocking(move || {
            let database = app.state::<Database>();
            let result = run_tool(&database, &name, arguments, access, &tag);
            if let Ok((_, pages)) = &result
                && !pages.is_empty()
            {
                let _ = app.emit(CHANGED_EVENT, json!({ "pageIds": pages, "source": "mcp" }));
            }
            result
        })
        .await
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(match result {
            Ok((value, _)) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]),
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        }
        .into())
    }
}

// ---------------- 服务生命周期 ----------------

pub struct McpServer {
    dir: PathBuf,
    config: Mutex<McpConfig>,
    running: Mutex<Option<CancellationToken>>,
    error: Mutex<Option<String>>,
}

fn token_matches(header: Option<&str>, token: &str) -> bool {
    let Some(given) = header.and_then(|value| value.strip_prefix("Bearer ")) else { return false };
    // 逐字节比较全部内容，耗时不随第一个不同字节变化。
    given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

async fn require_token(AxumState(token): AxumState<Arc<String>>, request: Request, next: Next) -> Response {
    let header = request.headers().get(AUTHORIZATION).and_then(|value| value.to_str().ok());
    if token_matches(header, &token) {
        next.run(request).await
    } else {
        (StatusCode::UNAUTHORIZED, "logseq-first MCP：令牌不对或缺失").into_response()
    }
}

impl McpServer {
    pub fn new(dir: PathBuf) -> Self {
        let config = load_config(&dir);
        Self { dir, config: Mutex::new(config), running: Mutex::new(None), error: Mutex::new(None) }
    }

    fn config(&self) -> McpConfig {
        self.config.lock().map(|config| config.clone()).unwrap_or_default()
    }

    fn stop(&self) {
        if let Ok(mut running) = self.running.lock()
            && let Some(cancel) = running.take()
        {
            cancel.cancel();
        }
    }

    /// 按当前配置（重新）启动；关闭时只停止。
    pub fn restart(&self, app: &AppHandle) {
        self.stop();
        let config = self.config();
        let error = if config.enabled { self.start(app, &config).err() } else { None };
        if let Ok(mut slot) = self.error.lock() {
            *slot = error;
        }
    }

    /// 每两秒看一下 mcp.json 有没有被别的程序（例如 `--mcp-install`）改过，改了就按新配置重启服务。
    pub fn watch(app: AppHandle) {
        std::thread::spawn(move || {
            let server = app.state::<McpServer>();
            let mut seen = config_mtime(&server.dir);
            loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let now = config_mtime(&server.dir);
                if now == seen {
                    continue;
                }
                seen = now;
                let fresh = load_config(&server.dir);
                let changed = match server.config.lock() {
                    Ok(mut config) if *config != fresh => {
                        *config = fresh;
                        true
                    }
                    _ => false,
                };
                if changed {
                    server.restart(&app);
                }
            }
        });
    }

    fn start(&self, app: &AppHandle, config: &McpConfig) -> Result<()> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", config.port))
            .map_err(|error| format!("端口 {} 被占用或无法监听：{error}", config.port))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let cancel = CancellationToken::new();
        let server = NotesServer { app: app.clone(), access: config.access, tag: config.private_tag.clone() };
        let http = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None)
            .enforce_origin_validation();
        let mut http = http;
        http.cancellation_token = cancel.child_token();
        let service: StreamableHttpService<NotesServer, LocalSessionManager> =
            StreamableHttpService::new(move || Ok(server.clone()), Default::default(), http);
        let token = Arc::new(config.token.clone());
        let router = axum::Router::new()
            .route_service("/mcp", service)
            .layer(axum::middleware::from_fn_with_state(token, require_token));
        let stopped = cancel.clone();
        tauri::async_runtime::spawn(async move {
            match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => {
                    let _ = axum::serve(listener, router).with_graceful_shutdown(stopped.cancelled_owned()).await;
                }
                Err(error) => eprintln!("MCP 服务启动失败：{error}"),
            }
        });
        if let Ok(mut running) = self.running.lock() {
            *running = Some(cancel);
        }
        Ok(())
    }

    fn status(&self) -> Status {
        let config = self.config();
        Status {
            url: format!("http://127.0.0.1:{}/mcp", config.port),
            running: self.running.lock().map(|running| running.is_some()).unwrap_or(false),
            error: self.error.lock().ok().and_then(|error| error.clone()),
            exe_path: std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default(),
            dev_build: std::env::current_exe().is_ok_and(|path| install::is_dev_build(&path)),
            tools: tool_names(config.access),
            config,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    #[serde(flatten)]
    config: McpConfig,
    running: bool,
    error: Option<String>,
    url: String,
    exe_path: String,
    dev_build: bool,
    tools: Vec<&'static str>,
}

#[tauri::command]
pub fn mcp_status(server: State<McpServer>) -> Status {
    server.status()
}

#[tauri::command]
pub fn mcp_configure(
    app: AppHandle,
    server: State<McpServer>,
    enabled: bool,
    port: u16,
    access: Access,
    private_tag: String,
) -> Result<Status> {
    if port < 1024 {
        return Err("端口请用 1024 到 65535 之间的数字".into());
    }
    let private_tag = private_tag.trim().trim_start_matches('#').to_owned();
    {
        let mut config = server.config.lock().map_err(|_| "无法读取 MCP 设置")?;
        config.enabled = enabled;
        config.port = port;
        config.access = access;
        config.private_tag = if private_tag.is_empty() { "私密".into() } else { private_tag };
        save_config(&server.dir, &config)?;
    }
    server.restart(&app);
    Ok(server.status())
}

#[tauri::command]
pub fn mcp_new_token(app: AppHandle, server: State<McpServer>) -> Result<Status> {
    {
        let mut config = server.config.lock().map_err(|_| "无法读取 MCP 设置")?;
        config.token = new_token();
        save_config(&server.dir, &config)?;
    }
    server.restart(&app);
    Ok(server.status())
}

fn current_exe() -> Result<PathBuf> {
    std::env::current_exe().map_err(|e| format!("找不到本程序的位置：{e}"))
}

/// 本机装了哪些 AI 客户端、是否已经接入。
#[tauri::command]
pub async fn mcp_clients() -> Result<Vec<install::Client>> {
    let exe = current_exe()?;
    tauri::async_runtime::spawn_blocking(move || install::detect(&exe)).await.map_err(|e| e.to_string())
}

/// 一键接入：打开 MCP 服务，再把 logseq-first 写进客户端配置。
#[tauri::command]
pub async fn mcp_connect(app: AppHandle, id: String) -> Result<String> {
    {
        let server = app.state::<McpServer>();
        let mut config = server.config.lock().map_err(|_| "无法读取 MCP 设置")?;
        if !config.enabled {
            config.enabled = true;
            save_config(&server.dir, &config)?;
            drop(config);
            server.restart(&app);
        }
    }
    let exe = current_exe()?;
    tauri::async_runtime::spawn_blocking(move || {
        let clients = install::detect(&exe);
        let item = clients.iter().find(|item| item.id == id).ok_or("没有找到这个客户端")?;
        install::connect(item, &exe)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn mcp_disconnect(id: String) -> Result<String> {
    let exe = current_exe()?;
    tauri::async_runtime::spawn_blocking(move || {
        let clients = install::detect(&exe);
        let item = clients.iter().find(|item| item.id == id).ok_or("没有找到这个客户端")?;
        install::disconnect(item)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_follow_access_levels() {
        assert_eq!(tool_names(Access::Read), ["search_notes", "read_page", "read_journal", "list_tasks"]);
        assert!(tool_names(Access::Append).contains(&"append_to_journal"));
        assert!(!tool_names(Access::Append).contains(&"update_block"));
        assert_eq!(tool_names(Access::Modify).len(), TOOLS.len());
        for tool in tool_list(Access::Modify) {
            assert_eq!(tool.input_schema.get("type"), Some(&json!("object")), "{}", tool.name);
        }
    }

    #[test]
    fn token_check_needs_exact_bearer() {
        let token = "a".repeat(48);
        assert!(token_matches(Some(&format!("Bearer {token}")), &token));
        assert!(!token_matches(Some(&token), &token));
        assert!(!token_matches(Some("Bearer aaa"), &token));
        assert!(!token_matches(None, &token));
        assert_eq!(new_token().len(), 48);
        assert_ne!(new_token(), new_token());
    }

    #[test]
    fn config_survives_damage_and_keeps_token() {
        let dir = std::env::temp_dir().join(format!("mcp-config-{}", new_token()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CONFIG_FILE), "{broken").unwrap();
        let first = load_config(&dir);
        assert!(!first.enabled);
        assert_eq!(first.access, Access::Append);
        assert_eq!(load_config(&dir).token, first.token);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn today_is_a_date() {
        let day = today();
        assert_eq!(day.len(), 10);
        assert_eq!(&day[4..5], "-");
    }
}
