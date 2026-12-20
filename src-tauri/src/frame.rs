use tauri::{AppHandle, ipc::Response};

// Only the dedicated video webview is captured, never the desktop or notes window.
#[tauri::command]
pub async fn capture_video_frame(app: AppHandle) -> Result<Response, String> {
    #[cfg(windows)]
    {
        use tauri::Manager;
        use webview2_com::{
            CapturePreviewCompletedHandler,
            Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
        };
        use windows::Win32::System::Com::{
            IStream, STREAM_SEEK_END, STREAM_SEEK_SET, StructuredStorage::CreateStreamOnHGlobal,
        };
        fn read(stream: &IStream) -> Result<Vec<u8>, String> {
            let mut len = 0;
            // The COM stream is local to the UI thread. Seek measures the PNG length
            // before allocating the exact buffer passed to Read.
            unsafe {
                stream
                    .Seek(0, STREAM_SEEK_END, Some(&mut len))
                    .map_err(|e| e.to_string())?;
                if !(8..=48_000_000).contains(&len) {
                    return Err("截图为空或超出大小限制".into());
                }
                stream
                    .Seek(0, STREAM_SEEK_SET, None)
                    .map_err(|e| e.to_string())?;
                let mut buf = vec![0u8; len as usize];
                let mut count = 0;
                stream
                    .Read(buf.as_mut_ptr().cast(), len as u32, Some(&mut count))
                    .ok()
                    .map_err(|e| e.to_string())?;
                if u64::from(count) != len {
                    return Err("截图读取不完整".into());
                }
                Ok(buf)
            }
        }
        let web = app.get_webview("video-view").ok_or("请先打开应用内视频")?;
        let (tx, rx) = std::sync::mpsc::channel();
        web.with_webview(move |web| {
            let callback_tx = tx.clone();
            let result = (|| -> windows::core::Result<()> {
                // WebView2 and its completion handler run on the same COM apartment.
                unsafe {
                    let stream = CreateStreamOnHGlobal(Default::default(), true)?;
                    let copy = stream.clone();
                    let callback =
                        CapturePreviewCompletedHandler::create(Box::new(move |status| {
                            let _ = callback_tx
                                .send(status.map_err(|e| e.to_string()).and_then(|_| read(&copy)));
                            Ok(())
                        }));
                    web.controller().CoreWebView2()?.CapturePreview(
                        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                        &stream,
                        &callback,
                    )
                }
            })();
            if let Err(e) = result {
                let _ = tx.send(Err(e.to_string()));
            }
        })
        .map_err(|e| e.to_string())?;
        let data = tauri::async_runtime::spawn_blocking(move || {
            rx.recv_timeout(std::time::Duration::from_secs(8))
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "截图超时")??;
        Ok(Response::new(data))
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("网页播放器截图目前仅支持 Windows".into())
    }
}
