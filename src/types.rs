//! Input (DOM snapshot from `inspect.js`), output (report) and error types.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

// ---------------------------------------------------------------- CLI input

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

impl FromStr for Viewport {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || format!("invalid viewport '{s}': expected WIDTHxHEIGHT, e.g. 390x844");
        let (w, h) = s.trim().split_once(['x', 'X']).ok_or_else(bad)?;
        let width: u32 = w.parse().map_err(|_| bad())?;
        let height: u32 = h.parse().map_err(|_| bad())?;
        if width == 0 || height == 0 || width > 10_000 || height > 10_000 {
            return Err(bad());
        }
        Ok(Viewport { width, height })
    }
}

impl fmt::Display for Viewport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

// ------------------------------------------------- snapshot (from inspect.js)

/// Everything the rules need about one rendered page at one viewport.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Snapshot {
    /// Layout viewport width (`documentElement.clientWidth`).
    pub vw: f64,
    /// `scrollingElement.scrollWidth`.
    pub scroll_w: f64,
    /// Visible elements in document order. `parent` indexes into this list.
    pub els: Vec<El>,
}

/// A visible element (passes `checkVisibility` incl. opacity/visibility).
/// Coordinates are document-relative CSS pixels.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct El {
    pub sel: String,
    /// Lowercase tag name.
    pub tag: String,
    /// Index of the nearest visible ancestor in `Snapshot::els`.
    pub parent: Option<usize>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// `getClientRects()` as `[x, y, w, h]` (several for wrapped inline boxes).
    pub rects: Vec<[f64; 4]>,
    /// Matches `a, button, input, select, [role=button]`.
    pub interactive: bool,
    /// Has a direct, non-whitespace text node child.
    pub text: bool,
    /// Computed `overflow-x` / `overflow-y`.
    pub ox: String,
    pub oy: String,
    pub scroll_w: f64,
    pub scroll_h: f64,
    pub client_w: f64,
    pub client_h: f64,
    /// Computed `color` / `background-color`.
    pub color: String,
    pub bg: String,
    /// `background-image` is not `none`.
    pub bg_img: bool,
    pub font_size: f64,
    pub font_weight: u32,
    /// Computed `display`, `flex-direction`, `align-items`, `position`.
    pub display: String,
    pub flex_dir: String,
    pub align_items: String,
    pub pos: String,
    /// Only for loaded `<img>` elements.
    pub img: Option<Img>,
}

/// Intrinsic vs rendered size of an `<img>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Img {
    pub nat_w: f64,
    pub nat_h: f64,
    /// Content-box size (rect minus padding and border).
    pub w: f64,
    pub h: f64,
    /// Computed `object-fit`.
    pub fit: String,
}

impl El {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn has_area(&self) -> bool {
        self.w > 0.0 && self.h > 0.0
    }
}

// ------------------------------------------------------------------- output

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub viewport: String,
    pub rule: &'static str,
    pub severity: Severity,
    pub selector: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub errors: usize,
    pub warnings: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub url: String,
    pub summary: Summary,
    pub issues: Vec<Issue>,
}

impl Report {
    pub fn new(url: String, issues: Vec<Issue>) -> Self {
        let errors = issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count();
        let summary = Summary {
            errors,
            warnings: issues.len() - errors,
        };
        Report {
            url,
            summary,
            issues,
        }
    }
}

// ------------------------------------------------------------------- errors

/// Tool failures (not lint findings). Each carries an actionable hint.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no Chrome/Chromium executable found: {0}")]
    BrowserNotFound(String),
    #[error("failed to launch or talk to the browser: {0}")]
    Browser(String),
    #[error("navigation to {url} failed: {reason}")]
    Navigation { url: String, reason: String },
    #[error("page inspection failed: {0}")]
    Inspect(String),
}

impl Error {
    /// `{"error": ..., "hint": ...}` as emitted on stderr / in MCP tool errors.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "error": self.to_string(), "hint": self.hint() })
    }

    pub fn hint(&self) -> &'static str {
        match self {
            Error::BrowserNotFound(_) => {
                "install Chrome/Chromium or set CHROME=/path/to/chrome"
            }
            Error::Browser(_) => {
                "check that CHROME points to a working Chrome/Chromium binary and that it can start headless"
            }
            Error::Navigation { .. } => {
                "check the URL is reachable from this machine (is the dev server running? include the scheme, e.g. http://localhost:3000)"
            }
            Error::Inspect(_) => {
                "the page may have navigated away or blocked script execution; retry, or report the URL as a ui-lint bug"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_viewports() {
        assert_eq!(
            "390x844".parse::<Viewport>().unwrap(),
            Viewport {
                width: 390,
                height: 844
            }
        );
        assert!("390".parse::<Viewport>().is_err());
        assert!("0x844".parse::<Viewport>().is_err());
        assert!("axb".parse::<Viewport>().is_err());
    }

    #[test]
    fn report_counts_severities() {
        let issue = |severity| Issue {
            viewport: "1x1".into(),
            rule: "r",
            severity,
            selector: "s".into(),
            detail: "d".into(),
        };
        let r = Report::new(
            "u".into(),
            vec![
                issue(Severity::Error),
                issue(Severity::Warning),
                issue(Severity::Error),
            ],
        );
        assert_eq!((r.summary.errors, r.summary.warnings), (2, 1));
    }
}
