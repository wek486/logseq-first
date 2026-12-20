// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(mobile)]
fn main() {}

#[cfg(desktop)]
fn main() {
    if std::env::args().any(|arg| arg == "--mcp-stdio") {
        std::process::exit(logseq_first_lib::mcp_stdio());
    }
    // `--mcp-install [客户端…]`、`--mcp-uninstall [客户端…]`、`--mcp-clients`：接入本机 AI 客户端。
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(command) = args.first().filter(|arg| matches!(arg.as_str(), "--mcp-install" | "--mcp-uninstall" | "--mcp-clients")) {
        attach_console();
        std::process::exit(logseq_first_lib::mcp_install(command, &args[1..]));
    }
    logseq_first_lib::run()
}

/// 发布版是窗口程序，从命令行运行时默认看不到输出；没有被重定向时接回父进程的控制台。
#[cfg(windows)]
fn attach_console() {
    unsafe extern "system" {
        fn GetStdHandle(id: u32) -> isize;
        fn AttachConsole(process: u32) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: 两个都是没有前置条件的 Win32 调用，只读写本进程的标准句柄。
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        if handle == 0 || handle == -1 {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(all(desktop, not(windows)))]
fn attach_console() {}
