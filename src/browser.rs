//! Chrome lifecycle over CDP: launch, per-viewport page, inspection script.

use crate::types::{Error, Snapshot, Viewport};
use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::emulation::{
    SetDeviceMetricsOverrideParams, SetScrollbarsHiddenParams,
};
use futures::StreamExt;
use std::path::PathBuf;
use tokio::task::JoinHandle;

const INSPECT_JS: &str = include_str!("inspect.js");

pub struct Session {
    browser: Browser,
    handler: JoinHandle<()>,
    profile_dir: PathBuf,
}

impl Session {
    pub async fn launch() -> Result<Self, Error> {
        // Own profile dir per run so concurrent invocations don't collide.
        let profile_dir = std::env::temp_dir().join(format!("ui-lint-{}", std::process::id()));
        let mut cfg = BrowserConfig::builder().user_data_dir(&profile_dir);
        // Chrome refuses to start as root with the sandbox enabled (containers, CI).
        if running_as_root() {
            cfg = cfg.no_sandbox();
        }
        let cfg = cfg.build().map_err(Error::BrowserNotFound)?;
        let (browser, mut handler) = Browser::launch(cfg)
            .await
            .map_err(|e| Error::Browser(e.to_string()))?;
        let handler = tokio::spawn(async move { while handler.next().await.is_some() {} });
        Ok(Session {
            browser,
            handler,
            profile_dir,
        })
    }

    /// Opens `url` in a fresh tab sized to `vp` and returns the DOM snapshot.
    pub async fn inspect(&self, url: &str, vp: Viewport) -> Result<Snapshot, Error> {
        let browser_err = |e: chromiumoxide::error::CdpError| Error::Browser(e.to_string());
        let page = self
            .browser
            .new_page("about:blank")
            .await
            .map_err(browser_err)?;
        // Desktop-style layout at exactly vp.width CSS px, overlay-like
        // (hidden) scrollbars so clientWidth == viewport width.
        let metrics = SetDeviceMetricsOverrideParams::new(vp.width, vp.height, 1.0, false);
        page.execute(metrics).await.map_err(browser_err)?;
        page.execute(SetScrollbarsHiddenParams::new(true))
            .await
            .map_err(browser_err)?;

        page.goto(url).await.map_err(|e| Error::Navigation {
            url: url.to_string(),
            reason: e.to_string(),
        })?;

        let snap = page
            .evaluate_expression(INSPECT_JS)
            .await
            .map_err(|e| Error::Inspect(e.to_string()))?
            .into_value::<Snapshot>()
            .map_err(|e| Error::Inspect(e.to_string()))?;
        let _ = page.close().await;
        Ok(snap)
    }

    pub async fn close(mut self) {
        let _ = self.browser.close().await;
        let _ = self.browser.wait().await;
        self.handler.abort();
        let _ = std::fs::remove_dir_all(&self.profile_dir);
    }
}

#[cfg(unix)]
fn running_as_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    // /proc/self is owned by the process's effective uid (Linux); elsewhere
    // fall back to the conventional env var.
    std::fs::metadata("/proc/self")
        .map(|m| m.uid() == 0)
        .unwrap_or_else(|_| std::env::var("USER").is_ok_and(|u| u == "root"))
}

#[cfg(not(unix))]
fn running_as_root() -> bool {
    false
}
