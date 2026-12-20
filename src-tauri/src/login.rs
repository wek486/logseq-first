//! 视频网站登录窗口。
//!
//! 嵌入播放器的 iframe 带沙箱，不能弹出登录窗口；登录改为打开一个独立的应用窗口。
//! 这个窗口和主窗口共用同一个 WebView2 用户数据目录，登录后的 Cookie 会被播放器 iframe 用上
//! （B 站登录后嵌入播放器可以选更高清晰度）。
//! 登录窗口不在任何 capability 里，网页拿不到 Tauri 命令；顶层跳转也只允许留在对应网站的域名内。
//! 窗口关闭时通知主窗口，让播放器重新加载以带上新的登录状态。

use tauri::AppHandle;

struct Site {
    label: &'static str,
    title: &'static str,
    url: &'static str,
    hosts: &'static [&'static str],
}

fn site(name: &str) -> Option<Site> {
    match name {
        "bilibili" => Some(Site {
            label: "login-bilibili",
            title: "登录 B站",
            url: "https://passport.bilibili.com/login",
            hosts: &["bilibili.com", "biliapi.net", "hdslb.com", "geetest.com"],
        }),
        "youtube" => Some(Site {
            label: "login-youtube",
            title: "登录 YouTube",
            url: "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F",
            hosts: &["google.com", "youtube.com", "gstatic.com"],
        }),
        _ => None,
    }
}

fn allowed(hosts: &[&str], url: &tauri::Url) -> bool {
    if url.scheme() != "https" {
        return url.scheme() == "about";
    }
    let Some(host) = url.host_str() else { return false };
    hosts.iter().any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

/// 打开（或聚焦）视频网站的登录窗口。Windows 上在同步命令里建窗口可能死锁，所以用 async。
#[tauri::command]
pub async fn open_site_login(app: AppHandle, site_name: String) -> Result<(), String> {
    let site = site(&site_name).ok_or("不支持登录这个网站")?;
    open_window(app, site, site_name)
}

#[cfg(not(desktop))]
fn open_window(_app: AppHandle, _site: Site, _site_name: String) -> Result<(), String> {
    Err("当前平台不支持打开登录窗口".into())
}

#[cfg(desktop)]
fn open_window(app: AppHandle, site: Site, site_name: String) -> Result<(), String> {
    use tauri::{Emitter, EventTarget, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

    if let Some(window) = app.get_webview_window(site.label) {
        window.unminimize().map_err(|error| error.to_string())?;
        window.show().map_err(|error| error.to_string())?;
        return window.set_focus().map_err(|error| error.to_string());
    }
    let url = tauri::Url::parse(site.url).map_err(|error| error.to_string())?;
    let hosts = site.hosts;
    let window = WebviewWindowBuilder::new(&app, site.label, WebviewUrl::External(url))
        .title(site.title)
        .inner_size(960.0, 720.0)
        .center()
        .on_navigation(move |url| allowed(hosts, url))
        .build()
        .map_err(|error| error.to_string())?;
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            let _ = handle.emit_to(EventTarget::webview_window(crate::MAIN_WINDOW), "site-login-closed", &site_name);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_windows_stay_on_their_own_site() {
        let bilibili = site("bilibili").expect("site");
        let check = |url: &str| allowed(bilibili.hosts, &url.parse().expect("url"));
        assert!(check("https://passport.bilibili.com/login"));
        assert!(check("https://www.bilibili.com/"));
        assert!(!check("https://bilibili.com.evil.com/"));
        assert!(!check("http://www.bilibili.com/"));
        assert!(!check("https://example.com/"));
        assert!(site("other").is_none());
    }
}
