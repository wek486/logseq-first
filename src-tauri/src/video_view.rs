//! 内嵌在主窗口里的原生视频播放器。
//!
//! 笔记块里的 iframe 播放器属于第三方上下文，拿不到 B 站 / YouTube 的登录 Cookie。
//! 这里在主窗口上叠一个子 webview 直接打开视频页，它是第一方访问，
//! 会带上登录窗口里保存的 Cookie（同一个 WebView2 用户数据目录）。
//!
//! - B 站打开完整视频页：外链播放器页（player.bilibili.com）登录后仍然不能选清晰度和倍速，
//!   完整视频页可以。页面加载后自动切到播放器自带的“网页全屏”，看起来只剩播放器。
//! - YouTube 打开 /embed/ 播放器页，它本身就带清晰度和倍速设置。
//!
//! 安全边界：
//! - 子 webview 不在任何 capability 里，网页调不到 Tauri 命令；顶层跳转限定在平台域名内。
//! - 地址只由 Rust 根据校验过的视频 ID 拼出来，前端不能传任意 URL。
//! - 播放状态由 Rust 主动执行固定脚本读取（eval_with_callback），网页不能主动给我们发数据。
//! - 快捷键（Alt+N 记录、Alt+Q 回到笔记）和“点了视频”也是同样拉取：注入脚本只把它们记进页面里的一个队列，
//!   由前端定时取走，并且只认三种固定信号。网页就算伪造信号，最多也只是打开 / 收起笔记栏。
//!
//! 需要 Tauri 的 `unstable` 特性（多 webview）。

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{sync::LazyLock, time::Duration};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, Webview};

const LABEL: &str = "video-view";

static BILIBILI_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:BV[0-9A-Za-z]{10}|av[1-9][0-9]{0,11})$").expect("valid regex"));
static YOUTUBE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").expect("valid regex"));

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Bounds {
    fn valid(self) -> bool {
        [self.x, self.y, self.width, self.height].iter().all(|value| value.is_finite())
            && self.width >= 1.0
            && self.height >= 1.0
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    current_time: f64,
    duration: Option<f64>,
    paused: bool,
    playback_rate: f64,
}

/// 根据平台和视频 ID 拼出纯播放器页地址。不认识的平台或格式不对的 ID 一律拒绝。
fn player_url(platform: &str, id: &str, part: u32, start: f64) -> Result<Url, String> {
    let start = if start.is_finite() && start > 0.0 { start.floor() as u64 } else { 0 };
    let url = match platform {
        "bilibili" if BILIBILI_ID.is_match(id) && (1..10_000).contains(&part) => {
            format!("https://www.bilibili.com/video/{id}/?p={part}&t={start}")
        }
        "youtube" if YOUTUBE_ID.is_match(id) => {
            format!("https://www.youtube.com/embed/{id}?rel=0&playsinline=1&start={start}")
        }
        _ => return Err("无法识别的视频".into()),
    };
    Url::parse(&url).map_err(|error| error.to_string())
}

fn allowed_navigation(url: &Url) -> bool {
    if url.scheme() == "about" {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    url.scheme() == "https"
        && ["bilibili.com", "youtube.com", "youtube-nocookie.com", "google.com"]
            .iter()
            .any(|site| host == *site || host.ends_with(&format!(".{site}")))
}

/// 注入 B 站视频页的脚本：等播放器出现后点一次它自带的“网页全屏”按钮，让播放器铺满这块区域，
/// 并隐藏页面滚动条。只在 bilibili.com 的视频页生效；用户手动退出网页全屏后不会再切回去。
/// 选择器在 Phase 0 后实测过（.bpx-player-container[data-screen] / .bpx-player-ctrl-web），B 站改版时需要跟着改。
const BILIBILI_PLAYER_ONLY: &str = r#"(() => {
  if (!/(^|\.)bilibili\.com$/.test(location.hostname) || !/^\/(?:[\w-]+\/)?video\//.test(location.pathname)) return;
  const addStyle = () => {
    const style = document.createElement('style');
    style.textContent = 'html, body { overflow: hidden !important; }';
    (document.head || document.documentElement).appendChild(style);
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', addStyle); else addStyle();
  let clicks = 0;
  let tries = 0;
  const timer = setInterval(() => {
    const container = document.querySelector('.bpx-player-container');
    const screen = container && container.getAttribute('data-screen');
    if (screen === 'web' || screen === 'full' || ++tries > 120 || clicks >= 3) { clearInterval(timer); return; }
    const button = document.querySelector('.bpx-player-ctrl-web');
    if (screen && button) { button.click(); clicks++; }
  }, 500);
})();"#;

/// 视频页里按快捷键或点击时记一个信号。视频页获得键盘焦点后，主窗口收不到按键，只能这样转一手。
const VIDEO_SIGNALS: &str = r#"(() => {
  if (window.__logseqFirstVideoSignals) return;
  const queue = [];
  Object.defineProperty(window, '__logseqFirstVideoSignals', { value: queue });
  const push = (name) => { if (queue.length < 16 && queue[queue.length - 1] !== name) queue.push(name); };
  window.addEventListener('keydown', (event) => {
    if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const name = event.code === 'KeyN' ? 'record' : event.code === 'KeyQ' ? 'back' : event.code === 'KeyS' && event.isTrusted ? 'capture' : '';
    if (!name) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    push(name);
  }, true);
  window.addEventListener('pointerdown', () => push('pointer'), true);
})();"#;

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Signal {
    /// Alt+N：在当前时间记笔记
    Record,
    Capture,
    /// Alt+Q：回到笔记
    Back,
    /// 用户点了视频区域
    Pointer,
}

fn parse_signals(raw: &str) -> Vec<Signal> {
    serde_json::from_str::<Vec<serde_json::Value>>(raw)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .take(16)
        .collect()
}

fn view(app: &AppHandle) -> Option<Webview> {
    app.get_webview(LABEL)
}

fn place(webview: &Webview, bounds: Bounds) -> Result<(), String> {
    webview.set_position(LogicalPosition::new(bounds.x, bounds.y)).map_err(|error| error.to_string())?;
    webview.set_size(LogicalSize::new(bounds.width, bounds.height)).map_err(|error| error.to_string())
}

/// 打开或切换内嵌播放器。Windows 上创建 webview 必须避开同步命令，否则可能死锁，所以用 async。
#[tauri::command]
pub async fn open_video_view(
    app: AppHandle,
    platform: String,
    id: String,
    part: u32,
    start: f64,
    bounds: Bounds,
) -> Result<(), String> {
    if !bounds.valid() {
        return Err("播放器区域无效".into());
    }
    let url = player_url(&platform, &id, part, start)?;
    if let Some(webview) = view(&app) {
        webview.navigate(url).map_err(|error| error.to_string())?;
        place(&webview, bounds)?;
        return webview.show().map_err(|error| error.to_string());
    }
    let window = app.get_window(crate::MAIN_WINDOW).ok_or("找不到主窗口")?;
    let builder = tauri::webview::WebviewBuilder::new(LABEL, tauri::WebviewUrl::External(url))
        .on_navigation(allowed_navigation)
        .initialization_script(BILIBILI_PLAYER_ONLY)
        .initialization_script(VIDEO_SIGNALS);
    window
        .add_child(builder, LogicalPosition::new(bounds.x, bounds.y), LogicalSize::new(bounds.width, bounds.height))
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// 跟随前端布局同步位置和大小。
#[tauri::command]
pub fn set_video_view_bounds(app: AppHandle, bounds: Bounds) -> Result<(), String> {
    if !bounds.valid() {
        return Err("播放器区域无效".into());
    }
    match view(&app) {
        Some(webview) => place(&webview, bounds),
        None => Ok(()),
    }
}

/// 前端有弹窗或菜单需要盖住播放器区域时临时隐藏（原生图层总在网页内容之上）。
#[tauri::command]
pub fn set_video_view_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    let Some(webview) = view(&app) else { return Ok(()) };
    if visible { webview.show() } else { webview.hide() }.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn close_video_view(app: AppHandle) -> Result<(), String> {
    match view(&app) {
        Some(webview) => webview.close().map_err(|error| error.to_string()),
        None => Ok(()),
    }
}

/// 页面里的播放器元素。B 站部分编码会用 bwp-video 自定义元素，它也实现了 currentTime 等属性。
const FIND_VIDEO: &str = "document.querySelector('video, bwp-video')";

async fn evaluate(app: &AppHandle, script: String) -> Result<String, String> {
    let webview = view(app).ok_or("内嵌播放器没有打开")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    webview
        .eval_with_callback(script, move |result| {
            let _ = sender.send(result);
        })
        .map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || receiver.recv_timeout(Duration::from_secs(2)))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|_| "播放器没有响应".to_string())
}

/// 读取播放状态。页面还没加载出播放器时返回 None。前端以约 1 秒一次的频率采样，不传每一帧。
#[tauri::command]
pub async fn video_view_state(app: AppHandle, expected_part: Option<u32>, expected_id: Option<String>) -> Result<Option<PlayerState>, String> {
    let part = expected_part.unwrap_or(1);
    let id = expected_id.filter(|id| BILIBILI_ID.is_match(id)).unwrap_or_default();
    let script = format!(
        "(() => {{ try {{ const v = {FIND_VIDEO}; if (!v) return null;
           if ('{id}') {{
             const url = new URL(location.href);
             const playing = url.pathname.match(/[/]video[/](BV[0-9A-Za-z]{{10}})/)?.[1];
             if (Number(url.searchParams.get('p') || 1) !== {part} ||
                 (playing && '{id}'.startsWith('BV') && playing !== '{id}')) return null;
           }}
           const d = Number(v.duration);
           return {{ currentTime: Number(v.currentTime) || 0, duration: Number.isFinite(d) && d > 0 ? d : null,
                    paused: !!v.paused, playbackRate: Number(v.playbackRate) || 1 }};
         }} catch (e) {{ return null }} }})()"
    );
    let result = evaluate(&app, script).await?;
    Ok(serde_json::from_str::<Option<PlayerState>>(&result).unwrap_or(None))
}

/// 取走视频页里攒下的快捷键 / 点击信号。收到“记录”时把键盘焦点还给主界面，方便直接打字。
#[tauri::command]
pub async fn video_view_signals(app: AppHandle) -> Result<Vec<Signal>, String> {
    if view(&app).is_none() {
        return Ok(Vec::new());
    }
    let script = "(() => { try { const q = window.__logseqFirstVideoSignals; return Array.isArray(q) ? q.splice(0, 16) : [] } catch (e) { return [] } })()";
    let signals = parse_signals(&evaluate(&app, script.into()).await?);
    if (signals.contains(&Signal::Record) || signals.contains(&Signal::Capture))
        && let Some(main) = app.get_webview(crate::MAIN_WINDOW)
    {
        let _ = main.set_focus();
    }
    Ok(signals)
}

/// 控制播放：seek 跳到指定秒数（play 为 true 时同时播放），play / pause 控制播放，
/// rate 设置倍速（seconds 参数此时表示倍率，0.25～4）。倍速直接设置 video 元素，不依赖平台菜单。
#[tauri::command]
pub async fn video_view_control(app: AppHandle, action: String, seconds: Option<f64>, play: Option<bool>) -> Result<bool, String> {
    let command = match action.as_str() {
        "seek" => {
            let seconds = seconds.filter(|value| value.is_finite() && *value >= 0.0).ok_or("跳转时间无效")?;
            let play = if play.unwrap_or(true) { "v.play && v.play().catch(() => {});" } else { "" };
            format!("v.currentTime = {seconds}; {play}")
        }
        "play" => "v.play && v.play().catch(() => {});".into(),
        "pause" => "v.pause && v.pause();".into(),
        "rate" => {
            let rate = seconds.filter(|value| (0.25..=4.0).contains(value)).ok_or("倍速超出范围")?;
            format!("v.playbackRate = {rate};")
        }
        _ => return Err("未知的播放操作".into()),
    };
    let script = format!("(() => {{ try {{ const v = {FIND_VIDEO}; if (!v) return false; {command} return true }} catch (e) {{ return false }} }})()");
    Ok(evaluate(&app, script).await? == "true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_player_urls_only_from_valid_ids() {
        let bilibili = player_url("bilibili", "BV1sFUtzoErg", 2, 61.9).expect("url");
        assert_eq!(bilibili.as_str(), "https://www.bilibili.com/video/BV1sFUtzoErg/?p=2&t=61");
        assert_eq!(player_url("bilibili", "av170001", 1, 0.0).unwrap().path(), "/video/av170001/");
        assert_eq!(player_url("youtube", "dQw4w9WgXcQ", 1, 5.0).unwrap().path(), "/embed/dQw4w9WgXcQ");
        assert!(player_url("youtube", "dQw4w9WgXcQ&x=1", 1, 0.0).is_err());
        assert!(player_url("bilibili", "BV1sFUtzoErg", 0, 0.0).is_err());
        assert!(player_url("other", "x", 1, 0.0).is_err());
    }

    #[test]
    fn navigation_stays_on_video_sites() {
        let allowed = |url: &str| allowed_navigation(&url.parse().unwrap());
        assert!(allowed("https://player.bilibili.com/player.html"));
        assert!(allowed("https://www.youtube.com/embed/x"));
        assert!(!allowed("https://bilibili.com.evil.com/"));
        assert!(!allowed("http://www.bilibili.com/"));
        assert!(!allowed("file:///C:/"));
    }

    #[test]
    fn rejects_bad_bounds_and_parses_state() {
        assert!(!Bounds { x: 0.0, y: 0.0, width: 0.0, height: 10.0 }.valid());
        assert!(!Bounds { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 }.valid());
        let state: Option<PlayerState> =
            serde_json::from_str(r#"{"currentTime":61.5,"duration":197.2,"paused":false,"playbackRate":1.5}"#).unwrap();
        assert_eq!(state, Some(PlayerState { current_time: 61.5, duration: Some(197.2), paused: false, playback_rate: 1.5 }));
        assert_eq!(serde_json::from_str::<Option<PlayerState>>("null").unwrap(), None);
    }

    #[test]
    fn keeps_only_known_signals() {
        assert_eq!(parse_signals(r#"["record","evil",1,{"x":1},"pointer","back"]"#), [Signal::Record, Signal::Pointer, Signal::Back]);
        assert!(parse_signals("null").is_empty());
        assert!(parse_signals("not json").is_empty());
    }
}
