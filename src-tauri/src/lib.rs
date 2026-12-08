mod assets;
mod notes;
mod sqlite;
#[cfg(desktop)]
mod tray;

use tauri::Manager;

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let directory = app.path().app_data_dir()?;
            std::fs::create_dir_all(&directory)?;
            app.manage(notes::Database::new(directory).map_err(std::io::Error::other)?);
            app.manage(assets::video::VideoImports::default());
            #[cfg(desktop)]
            tray::install(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(desktop)]
            if window.label() == tray::MAIN_WINDOW
                && let tauri::WindowEvent::CloseRequested { api, .. } = event
            {
                match window.hide() {
                    Ok(()) => api.prevent_close(),
                    Err(error) => eprintln!("Could not hide the main window: {error}"),
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            assets::save_asset,
            assets::copy_clipboard_images,
            assets::video::begin_video_import,
            assets::video::append_video_import,
            assets::video::finish_video_import,
            assets::video::cancel_video_import,
            assets::video::copy_clipboard_video,
            notes::get_or_create_journal,
            notes::list_journals_before,
            notes::adjacent_journal,
            notes::find_pages,
            notes::list_page_choices,
            notes::list_page_index,
            notes::graphs::list_workspace_graphs,
            notes::graphs::create_workspace_graph,
            notes::graphs::switch_workspace_graph,
            notes::workspace::list_page_menus,
            notes::workspace::set_page_favorite,
            notes::workspace::move_page_to_trash,
            notes::workspace::restore_trashed_page,
            notes::workspace::export_note_graph,
            notes::workspace::import_note_pages,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
