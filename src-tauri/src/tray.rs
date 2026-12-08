use tauri::{
    App, AppHandle, Emitter, Manager,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

pub const MAIN_WINDOW: &str = "main";

fn show_main_window(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        window.unminimize()?;
        window.show()?;
        window.set_focus()?;
    }
    Ok(())
}

fn send_action(app: &AppHandle, action: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        window.emit_to(
            tauri::EventTarget::webview_window(MAIN_WINDOW),
            "tray-action",
            action,
        )?;
    } else if action == "tray-exit" {
        app.exit(0);
    }
    Ok(())
}

pub fn install(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let show = MenuItem::with_id(app, "tray-show", "显示主窗口", true, None::<&str>)?;
    let today = MenuItem::with_id(app, "tray-today", "打开今日日志", true, None::<&str>)?;
    let tasks = MenuItem::with_id(app, "tray-tasks", "查看任务", true, None::<&str>)?;
    let search = MenuItem::with_id(app, "tray-search", "搜索页面", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let exit = MenuItem::with_id(app, "tray-exit", "退出应用", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &today, &tasks, &search, &separator, &exit])?;
    let icon = app
        .default_window_icon()
        .ok_or_else(|| std::io::Error::other("The application icon is missing"))?;

    TrayIconBuilder::with_id("main-tray")
        .icon(icon.clone())
        .tooltip(
            app.config()
                .product_name
                .as_deref()
                .unwrap_or("logseq-first"),
        )
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let result = match event.id().as_ref() {
                "tray-show" => show_main_window(app),
                "tray-exit" => send_action(app, "tray-exit"),
                id @ ("tray-today" | "tray-tasks" | "tray-search") => {
                    show_main_window(app).and_then(|()| send_action(app, id))
                }
                _ => return,
            };
            if let Err(error) = result {
                eprintln!("Could not handle the tray menu action: {error}");
            }
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) && let Err(error) = show_main_window(tray.app_handle())
            {
                eprintln!("Could not show the main window: {error}");
            }
        })
        .build(app)?;
    Ok(())
}
