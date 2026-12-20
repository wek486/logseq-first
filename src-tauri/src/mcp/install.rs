//! 一键把 logseq-first 接到本机的 AI 客户端：找到客户端的 MCP 配置文件，写入
//! `"logseq-first": { "command": "<本程序>", "args": ["--mcp-stdio"] }`。
//! 用 stdio 转发的好处是不用填令牌：转发器自己从应用数据目录读。
//!
//! 应用设置里的「一键连接」按钮和命令行 `logseq-first --mcp-install` 都走这里，
//! 所以能跑命令的 AI（Claude Code、Cursor 等）也可以替用户完成配置。

use serde::Serialize;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

/// 写进各客户端配置里的名字。
pub const SERVER_NAME: &str = "logseq-first";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Format {
    /// `{"mcpServers": {名字: {command, args}}}`：Claude Desktop、Cursor、Claude Code 的 ~/.claude.json。
    McpServers,
    /// `{"servers": {名字: {type: "stdio", command, args}}}`：VS Code。
    VsCode,
}

/// 一个可以连接的客户端。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub id: String,
    pub name: String,
    /// 会被修改的配置文件；Claude Code 用自己的命令行时为空。
    pub config_path: Option<String>,
    /// 配置里已经有 logseq-first。
    pub connected: bool,
    /// 已经有 logseq-first，但指向别的程序（例如换了安装位置）。
    pub outdated: bool,
    /// 连接后用户还要做什么。
    pub next_step: &'static str,
    #[serde(skip)]
    target: Target,
}

#[derive(Clone, Debug)]
enum Target {
    File(PathBuf, Format),
    ClaudeCli(PathBuf),
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

/// 各系统上「应用配置」目录：Windows 是 %APPDATA%，macOS 是 ~/Library/Application Support，Linux 是 ~/.config。
fn config_root() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else {
        env_dir("XDG_CONFIG_HOME").or_else(|| home().map(|home| home.join(".config")))
    }
}

/// 在 PATH 里找可以直接启动的 claude 程序（Windows 上只认 .exe，.cmd 要经过 cmd 转义，容易出错）。
fn claude_cli() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe"] } else { &["claude"] };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    // 官方安装脚本放在 ~/.local/bin，有时还没进 PATH。
    if let Some(home) = home() {
        dirs.push(home.join(".local").join("bin"));
    }
    dirs.iter().flat_map(|dir| names.iter().map(move |name| dir.join(name))).find(|path| path.is_file())
}

fn client(id: &str, name: &str, target: Target, next_step: &'static str) -> Client {
    Client { id: id.into(), name: name.into(), config_path: None, connected: false, outdated: false, next_step, target }
}

/// 找出本机装了的客户端（只看配置目录或程序是否存在，不启动任何东西）。
pub fn detect(exe: &Path) -> Vec<Client> {
    let mut found = Vec::new();
    let restart_desktop = "完全退出 Claude Desktop（托盘图标里也要退出）再打开，就能在对话里用了";
    if let Some(root) = config_root() {
        let dir = root.join("Claude");
        if dir.is_dir() {
            let file = dir.join("claude_desktop_config.json");
            found.push(client("claude-desktop", "Claude Desktop", Target::File(file, Format::McpServers), restart_desktop));
        }
    }
    // 微软商店 / MSIX 版 Claude Desktop 的配置在应用包的虚拟目录里。
    if cfg!(windows)
        && let Some(packages) = env_dir("LOCALAPPDATA").map(|dir| dir.join("Packages"))
        && let Ok(entries) = std::fs::read_dir(&packages)
    {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let dir = entry.path().join("LocalCache").join("Roaming").join("Claude");
            if name.starts_with("Claude_") && dir.is_dir() {
                let file = dir.join("claude_desktop_config.json");
                found.push(client("claude-desktop-store", "Claude Desktop（商店版）", Target::File(file, Format::McpServers), restart_desktop));
            }
        }
    }
    if let Some(cli) = claude_cli() {
        found.push(client("claude-code", "Claude Code", Target::ClaudeCli(cli), "新开一个 Claude Code 会话就能用，/mcp 里能看到它"));
    } else if let Some(file) = home().map(|home| home.join(".claude.json")).filter(|file| file.is_file()) {
        found.push(client("claude-code", "Claude Code", Target::File(file, Format::McpServers), "新开一个 Claude Code 会话就能用，/mcp 里能看到它"));
    }
    if let Some(dir) = home().map(|home| home.join(".cursor")).filter(|dir| dir.is_dir()) {
        found.push(client("cursor", "Cursor", Target::File(dir.join("mcp.json"), Format::McpServers), "Cursor 会自动加载；如果没出现，到 设置 → MCP 里打开 logseq-first 的开关"));
    }
    if let Some(dir) = config_root().map(|root| root.join("Code").join("User")).filter(|dir| dir.is_dir()) {
        found.push(client("vscode", "VS Code", Target::File(dir.join("mcp.json"), Format::VsCode), "在 VS Code 的聊天里切到 Agent 模式，工具列表里勾上 logseq-first"));
    }
    for item in &mut found {
        refresh(item, exe);
    }
    found
}

fn refresh(item: &mut Client, exe: &Path) {
    let (connected, outdated) = match &item.target {
        Target::File(file, format) => {
            item.config_path = Some(file.display().to_string());
            match read_json(file).ok().and_then(|value| entry(&value, *format).cloned()) {
                Some(existing) => (true, existing.get("command").and_then(Value::as_str) != Some(&exe.display().to_string())),
                None => (false, false),
            }
        }
        // 用命令行配置的 Claude Code 去 ~/.claude.json 里看一眼（只读）。
        Target::ClaudeCli(_) => match home().map(|home| home.join(".claude.json")).and_then(|file| read_json(&file).ok()) {
            Some(value) => match entry(&value, Format::McpServers) {
                Some(existing) => (true, existing.get("command").and_then(Value::as_str) != Some(&exe.display().to_string())),
                None => (false, false),
            },
            None => (false, false),
        },
    };
    item.connected = connected;
    item.outdated = outdated;
}

fn section(format: Format) -> &'static str {
    match format {
        Format::McpServers => "mcpServers",
        Format::VsCode => "servers",
    }
}

fn entry(config: &Value, format: Format) -> Option<&Value> {
    config.get(section(format))?.get(SERVER_NAME)
}

fn read_json(file: &Path) -> Result<Value> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(error) => return Err(format!("读不了 {}：{error}", file.display())),
    };
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Err(format!("{} 不是标准 JSON（可能有注释），为了不弄坏它，没有修改。请手动添加", file.display())),
    }
}

fn server_entry(exe: &Path, format: Format) -> Value {
    let command = exe.display().to_string();
    match format {
        Format::McpServers => json!({ "command": command, "args": ["--mcp-stdio"] }),
        Format::VsCode => json!({ "type": "stdio", "command": command, "args": ["--mcp-stdio"] }),
    }
}

/// 在 JSON 配置里加入或去掉 logseq-first，其他内容原样保留。返回是否有改动。
fn edit_config(config: &mut Value, format: Format, server: Option<Value>) -> Result<bool> {
    let root = config.as_object_mut().ok_or("配置文件最外层不是对象")?;
    let key = section(format);
    match server {
        Some(server) => {
            let servers = root.entry(key).or_insert_with(|| Value::Object(Map::new()));
            let servers = servers.as_object_mut().ok_or_else(|| format!("配置里的 {key} 不是对象"))?;
            let changed = servers.get(SERVER_NAME) != Some(&server);
            servers.insert(SERVER_NAME.into(), server);
            Ok(changed)
        }
        None => Ok(root.get_mut(key).and_then(Value::as_object_mut).and_then(|servers| servers.remove(SERVER_NAME)).is_some()),
    }
}

fn write_file(file: &Path, format: Format, server: Option<Value>) -> Result<bool> {
    let mut config = read_json(file)?;
    if !edit_config(&mut config, format, server)? {
        return Ok(false);
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
    }
    if file.is_file() {
        let backup = file.with_extension("json.logseq-first.bak");
        std::fs::copy(file, &backup).map_err(|e| format!("无法备份 {}：{e}", file.display()))?;
    }
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())? + "\n";
    // 先写临时文件再改名，客户端不会读到写了一半的配置。
    let temp = file.with_extension("json.logseq-first.tmp");
    std::fs::write(&temp, text).map_err(|e| format!("无法写入 {}：{e}", file.display()))?;
    std::fs::rename(&temp, file).map_err(|e| format!("无法写入 {}：{e}", file.display()))?;
    Ok(true)
}

fn run_claude(cli: &Path, args: &[&str]) -> Result<String> {
    let output = std::process::Command::new(cli)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("无法运行 Claude Code 命令行：{e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    if output.status.success() { Ok(text) } else { Err(text.trim().to_owned()) }
}

/// 连接一个客户端。返回给用户看的结果。
pub fn connect(item: &Client, exe: &Path) -> Result<String> {
    match &item.target {
        Target::File(file, format) => {
            let changed = write_file(file, *format, Some(server_entry(exe, *format)))?;
            Ok(if changed { format!("已接入 {}。{}", item.name, item.next_step) } else { format!("{} 已经接好了", item.name) })
        }
        Target::ClaudeCli(cli) => {
            let exe = exe.display().to_string();
            // 先删再加，路径变了也能更新；没有旧配置时删除会失败，忽略。
            let _ = run_claude(cli, &["mcp", "remove", "--scope", "user", SERVER_NAME]);
            run_claude(cli, &["mcp", "add", "--scope", "user", SERVER_NAME, "--", &exe, "--mcp-stdio"])
                .map_err(|error| format!("Claude Code 没有接受配置：{error}"))?;
            Ok(format!("已接入 {}。{}", item.name, item.next_step))
        }
    }
}

/// 断开一个客户端（只删 logseq-first 这一项）。
pub fn disconnect(item: &Client) -> Result<String> {
    match &item.target {
        Target::File(file, format) => {
            write_file(file, *format, None)?;
            Ok(format!("已从 {} 移除 logseq-first", item.name))
        }
        Target::ClaudeCli(cli) => {
            run_claude(cli, &["mcp", "remove", "--scope", "user", SERVER_NAME]).map_err(|error| format!("移除失败：{error}"))?;
            Ok(format!("已从 {} 移除 logseq-first", item.name))
        }
    }
}

/// 程序在开发目录（target\debug）里时，客户端会占用它，重新编译前要先退出客户端。
pub fn is_dev_build(exe: &Path) -> bool {
    exe.components().any(|part| part.as_os_str() == "target")
}

/// 命令行：`logseq-first --mcp-install [客户端…]`、`--mcp-uninstall [客户端…]`、`--mcp-clients`。
/// 不写客户端名时处理所有找到的客户端。返回进程退出码。
pub fn cli(command: &str, names: &[String]) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            eprintln!("找不到本程序的位置：{error}");
            return 1;
        }
    };
    let clients = detect(&exe);
    if command == "--mcp-clients" {
        let list = serde_json::to_string_pretty(&clients).unwrap_or_default();
        println!("{list}");
        return 0;
    }
    if clients.is_empty() {
        println!("没有找到可以接入的 AI 客户端（支持 Claude Desktop、Claude Code、Cursor、VS Code）。");
        return 1;
    }
    let chosen: Vec<&Client> = if names.is_empty() {
        clients.iter().collect()
    } else {
        clients.iter().filter(|item| names.iter().any(|name| name == &item.id)).collect()
    };
    if chosen.is_empty() {
        let ids: Vec<&str> = clients.iter().map(|item| item.id.as_str()).collect();
        println!("没有找到这些客户端。本机可用的有：{}", ids.join("、"));
        return 1;
    }
    let installing = command == "--mcp-install";
    if installing && let Err(error) = super::enable_in_config() {
        println!("没能打开 MCP 服务：{error}");
        return 1;
    }
    let mut failed = false;
    for item in chosen {
        match if installing { connect(item, &exe) } else { disconnect(item) } {
            Ok(message) => println!("✓ {message}"),
            Err(error) => {
                failed = true;
                println!("✗ {}：{error}", item.name);
            }
        }
    }
    if installing {
        println!("logseq-first 需要开着（关掉窗口后会在托盘里）；没开时客户端第一次调用会自动把它打开。");
        if is_dev_build(&exe) {
            println!("注意：现在用的是开发版程序，客户端开着时会占用它，重新编译前请先退出客户端。");
        }
    }
    i32::from(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_keep_other_servers_and_order() {
        let mut config: Value = serde_json::from_str(
            r#"{"theme":"dark","mcpServers":{"other":{"command":"x"}},"zzz":1}"#,
        )
        .unwrap();
        let exe = Path::new("D:/All code demos/logseq-first.exe");
        assert!(edit_config(&mut config, Format::McpServers, Some(server_entry(exe, Format::McpServers))).unwrap());
        assert!(!edit_config(&mut config, Format::McpServers, Some(server_entry(exe, Format::McpServers))).unwrap());
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.starts_with(r#"{"theme":"dark","mcpServers":{"other":{"command":"x"},"logseq-first":"#));
        assert_eq!(config["mcpServers"][SERVER_NAME]["args"][0], "--mcp-stdio");
        assert!(edit_config(&mut config, Format::McpServers, None).unwrap());
        assert!(config["mcpServers"].get(SERVER_NAME).is_none());
        assert!(config["mcpServers"].get("other").is_some());
    }

    #[test]
    fn vscode_uses_servers_with_type() {
        let mut config = json!({});
        edit_config(&mut config, Format::VsCode, Some(server_entry(Path::new("/a/b"), Format::VsCode))).unwrap();
        assert_eq!(config["servers"][SERVER_NAME]["type"], "stdio");
    }

    #[test]
    fn files_are_backed_up_and_comments_refused() {
        let dir = std::env::temp_dir().join(format!("logseq-first-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mcp.json");
        std::fs::write(&file, "{\"mcpServers\":{}}").unwrap();
        assert!(write_file(&file, Format::McpServers, Some(json!({"command": "x"}))).unwrap());
        assert!(dir.join("mcp.json.logseq-first.bak").is_file());
        assert!(read_json(&file).unwrap()["mcpServers"][SERVER_NAME].is_object());
        std::fs::write(&file, "{\n // 注释\n \"servers\": {}\n}").unwrap();
        assert!(write_file(&file, Format::VsCode, Some(json!({}))).is_err());
        assert!(std::fs::read_to_string(&file).unwrap().contains("注释"));
        let missing = dir.join("new").join("mcp.json");
        assert!(write_file(&missing, Format::McpServers, Some(json!({"command": "x"}))).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dev_builds_are_recognised() {
        assert!(is_dev_build(Path::new("/p/src-tauri/target/debug/logseq-first")));
        assert!(!is_dev_build(Path::new("/opt/logseq-first/logseq-first")));
    }
}
