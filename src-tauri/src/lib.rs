#[cfg(any(desktop, target_os = "android"))]
mod ai;
#[cfg(desktop)]
mod catalog;
#[cfg(desktop)]
mod frame;
mod assets;
#[cfg(desktop)]
mod login;
#[cfg(desktop)]
mod mcp;
mod notes;
mod sqlite;
#[cfg(desktop)]
mod tray;
#[cfg(desktop)]
mod video_view;

use tauri::Manager;

/// 主窗口标签，登录窗口关闭时按它把事件发回主窗口。
#[cfg(desktop)]
pub(crate) const MAIN_WINDOW: &str = "main";

#[cfg(desktop)]
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

/// `--mcp-stdio` 模式：只做 MCP 转发，不打开窗口。
#[cfg(desktop)]
pub fn mcp_stdio() -> i32 {
    mcp::stdio::run()
}

/// `--mcp-install` / `--mcp-uninstall` / `--mcp-clients`：把 logseq-first 接到本机的 AI 客户端。
#[cfg(desktop)]
pub fn mcp_install(command: &str, names: &[String]) -> i32 {
    mcp::install::cli(command, names)
}

// Keep the mobile IPC allowlist limited to local note operations.
macro_rules! note_handler {
    ($($extra:tt)*) => {
        tauri::generate_handler![
            notes::get_or_create_journal,
            notes::list_journals_before,
            notes::adjacent_journal,
            notes::history::page_history,
            notes::backup::backup_status,
            notes::backup::backup_now,
            notes::backup::backup_settings,
            notes::backup::restore_backup,
            notes::history::restore_version,
            notes::lan::lan_pair,
            notes::lan::lan_sync_device,
            notes::devices::list_devices,
            notes::devices::revoke_device,
            notes::devices::set_device_auto,
            notes::devices::rename_this_device,
            assets::read_asset,
            notes::lan::lan_progress,
            notes::find_pages,
            notes::search::search_notes,
            notes::list_page_choices,
            notes::list_page_index,
            notes::graphs::list_workspace_graphs,
            notes::graphs::create_workspace_graph,
            notes::graphs::switch_workspace_graph,
            notes::workspace::list_page_menus,
            notes::workspace::set_page_favorite,
            notes::workspace::move_page_to_trash,
            notes::workspace::restore_trashed_page,
            notes::open_page,
            notes::load_page,
            notes::touch_recent_page,
            notes::list_recent_pages,
            notes::remove_recent_page,
            notes::list_tasks,
            notes::set_task_dates,
            notes::task_timing::set_task_timing,
            notes::task_timing::next_task_alert,
            notes::task_timing::ack_task_alert,
            notes::review::review_queue,
            notes::review::rate_card,
            notes::review::undo_card_review,
            notes::graph::get_graph,
            notes::list_backlinks,
            notes::create_block,
            notes::decor::list_note_decor,
            notes::decor::set_page_decor,
            notes::decor::set_block_decor,
            notes::decor::delete_block_subtrees,
            notes::decor::find_block_page,
            notes::create_panel_item,
            notes::update_block,
            notes::delete_block,
            notes::move_block,
            notes::drop_block,
            notes::set_subtrees_collapsed,
            notes::reveal_block,
            notes::set_blocks_marker,
            notes::create_comment_thread,
            notes::list_comments,
            notes::reply_to_thread,
            // 学习中心：课程、进度和课时笔记。课程的增删改只在电脑上做。
            notes::video::list_video_anchors,
            notes::courses::study_library,
            notes::courses::set_study,
            notes::courses::lesson_notes,
            notes::courses::add_lesson_note,
            notes::video::get_block_video,
            notes::video::save_video_progress,
            notes::video::set_video_meta,
            $($extra)*
        ]
    };
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().setup(|app| {
        let directory = app.path().app_data_dir()?;
        std::fs::create_dir_all(&directory)?;
        app.manage(notes::Database::new(directory.clone()).map_err(std::io::Error::other)?);
        notes::backup::start(app.handle().clone());
        #[cfg(mobile)]
        {
            // Videos play straight from the asset store; nothing else is reachable.
            let assets = directory.join("assets");
            std::fs::create_dir_all(&assets)?;
            app.asset_protocol_scope().allow_directory(&assets, false).map_err(std::io::Error::other)?;
        }
        #[cfg(target_os = "android")]
        {
            ai::keys::init(&directory);
            app.manage(ai::AiRuns::default());
        }
        #[cfg(desktop)]
        {
            app.manage(assets::video::VideoImports::default());
            app.manage(ai::AiRuns::default());
            app.manage(mcp::McpServer::new(directory));
            app.state::<mcp::McpServer>().restart(app.handle());
            mcp::McpServer::watch(app.handle().clone());
            app.manage(notes::lan::Lan::default());
            notes::lan::refresh(app.handle());
            tray::install(app)?;
        }
        Ok(())
    });

    #[cfg(target_os = "android")]
    let builder = builder.invoke_handler(note_handler!(
        notes::portable::prepare_portable_export,
        notes::portable::import_portable_graph,
        assets::import_picked_image,
        assets::import_picked_video,
        assets::video_file,
        ai::ai_preview,
        ai::ai_organize,
        ai::ai_cancel,
        ai::ai_insert_result,
        ai::ai_set_key,
        ai::ai_key_status,
        ai::ai_test_provider,
    ));
    #[cfg(target_os = "ios")]
    let builder = builder.invoke_handler(note_handler!());
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if window.label() == tray::MAIN_WINDOW
                && let tauri::WindowEvent::CloseRequested { api, .. } = event
            {
                match window.hide() {
                    Ok(()) => api.prevent_close(),
                    Err(error) => eprintln!("Could not hide the main window: {error}"),
                }
            }
        })
        .invoke_handler(note_handler!(
            greet,
            ai::ai_preview,
            ai::ai_organize,
            ai::ai_cancel,
            ai::ai_insert_result,
            ai::ai_set_key,
            ai::ai_key_status,
            ai::ai_test_provider,
            mcp::mcp_status,
            mcp::mcp_configure,
            mcp::mcp_new_token,
            mcp::mcp_clients,
            mcp::mcp_connect,
            mcp::mcp_disconnect,
            assets::save_asset,
            assets::copy_clipboard_images,
            assets::video::begin_video_import,
            assets::video::append_video_import,
            assets::video::finish_video_import,
            assets::video::cancel_video_import,
            assets::video::copy_clipboard_video,
            notes::lan::lan_start,
            notes::lan::lan_stop,
            notes::lan::lan_state,
            notes::devices::set_lan_listen,
            notes::backup::open_backup_folder,
            notes::workspace::export_note_graph,
            notes::workspace::import_note_pages,
            notes::courses::save_course,
            notes::courses::remove_course,
            catalog::bilibili_catalog,
            notes::subtitles::read_subtitles,
            notes::subtitles::save_subtitles,
            notes::courses::insert_study_items,
            ai::generate_study_items,
            frame::capture_video_frame,
            notes::video::list_video_resources,
            login::open_site_login,
            video_view::open_video_view,
            video_view::set_video_view_bounds,
            video_view::set_video_view_visible,
            video_view::close_video_view,
            video_view::video_view_state,
            video_view::video_view_control,
            video_view::video_view_signals,
        ));

    builder
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
