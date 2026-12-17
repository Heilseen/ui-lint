//! Geometric and visual rules. Pure functions over a `Snapshot`: no I/O.

use crate::types::{El, Issue, Severity, Snapshot};

/// Sub-pixel rounding tolerance for geometric comparisons.
const EPS: f64 = 0.5;
const OVERLAP_MIN_AREA: f64 = 4.0;
const TRUNCATION_TOLERANCE: f64 = 1.0;
const TOUCH_MAX_VW: f64 = 480.0;
const TOUCH_MIN: f64 = 44.0;
/// Edges within this distance count as aligned.
const ALIGNED: f64 = 1.0;
/// Top offsets in this range look like an accidental drift.
const DRIFT_MIN: f64 = 2.0;
const DRIFT_MAX: f64 = 6.0;
/// Max relative difference between rendered and natural image aspect ratio.
const DISTORTION_MAX: f64 = 0.15;

pub fn evaluate(snap: &Snapshot, viewport: &str) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut push = |rule, severity, selector: &str, detail: String| {
        out.push(Issue {
            viewport: viewport.to_string(),
            rule,
            severity,
            selector: selector.to_string(),
            detail,
        })
    };
    for f in [
        horizontal_overflow,
        element_overlap,
        text_truncation,
        touch_target_small,
        low_contrast,
        alignment_drift,
        image_distortion,
    ] {
        for (rule, severity, i, detail) in f(snap) {
            push(rule, severity, snap.els[i].sel.as_str(), detail);
        }
    }
    // Document-level overflow has no element index; emitted separately.
    if let Some(detail) = document_overflow(snap) {
        out.insert(
            0,
            Issue {
                viewport: viewport.to_string(),
                rule: "horizontal-overflow",
                severity: Severity::Error,
                selector: "html".into(),
                detail,
            },
        );
    }
    out
}

/// `(rule, severity, element index, detail)`
type Finding = (&'static str, Severity, usize, String);

fn ancestors(snap: &Snapshot, i: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(snap.els[i].parent, move |&p| snap.els[p].parent)
}

fn is_ancestor(snap: &Snapshot, anc: usize, i: usize) -> bool {
    ancestors(snap, i).any(|a| a == anc)
}

fn is_root(el: &El) -> bool {
    el.tag == "html" || el.tag == "body"
}

// ------------------------------------------------------ horizontal-overflow

/// The page itself scrolls horizontally (and the root doesn't hide it).
fn document_overflow(snap: &Snapshot) -> Option<String> {
    let excess = snap.scroll_w - snap.vw;
    if excess <= EPS {
        return None;
    }
    // overflow-x on <html>, or on <body> when <html> is `visible`, applies to
    // the viewport: hidden/clip means the user can't scroll sideways.
    let ox = |tag: &str| {
        snap.els
            .iter()
            .find(|e| e.tag == tag)
            .map(|e| e.ox.as_str())
    };
    let hides = |o: Option<&str>| matches!(o, Some("hidden" | "clip"));
    let html = ox("html");
    if hides(html) || (matches!(html, None | Some("visible")) && hides(ox("body"))) {
        return None;
    }
    Some(format!(
        "scrollWidth={} exceeds viewport={} (+{}px)",
        r(snap.scroll_w),
        r(snap.vw),
        r(excess)
    ))
}

/// Outermost elements whose right edge passes the viewport and that no
/// ancestor clips. Descendants of a reported element are not repeated.
fn horizontal_overflow(snap: &Snapshot) -> Vec<Finding> {
    let vw = snap.vw;
    let overflows = |e: &El| e.has_area() && e.right() > vw + EPS;
    // Ancestors with overflow-x != visible contain their content. For html/body
    // only hidden/clip counts: auto/scroll there just means "the page scrolls".
    let clips = |e: &El| {
        if is_root(e) {
            matches!(e.ox.as_str(), "hidden" | "clip")
        } else {
            e.ox != "visible"
        }
    };
    (0..snap.els.len())
        .filter(|&i| overflows(&snap.els[i]) && !is_root(&snap.els[i]))
        .filter(|&i| {
            !ancestors(snap, i).any(|a| {
                let a = &snap.els[a];
                clips(a) || (overflows(a) && !is_root(a))
            })
        })
        .map(|i| {
            let right = snap.els[i].right();
            (
                "horizontal-overflow",
                Severity::Error,
                i,
                format!(
                    "right={} exceeds viewport={} (+{}px)",
                    r(right),
                    r(vw),
                    r(right - vw)
                ),
            )
        })
        .collect()
}

// ---------------------------------------------------------- element-overlap

fn intersection(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if w > 0.0 && h > 0.0 {
        w * h
    } else {
        0.0
    }
}

/// Interactive/text elements that collide without being ancestor/descendant.
/// Uses client rects so wrapped inline elements aren't treated as one box.
fn element_overlap(snap: &Snapshot) -> Vec<Finding> {
    let cand: Vec<usize> = (0..snap.els.len())
        .filter(|&i| {
            let e = &snap.els[i];
            (e.interactive || e.text) && e.has_area() && !is_root(e)
        })
        .collect();
    let bbox = |e: &El| [e.x, e.y, e.w, e.h];
    let mut out = Vec::new();
    for (k, &i) in cand.iter().enumerate() {
        for &j in &cand[k + 1..] {
            let (a, b) = (&snap.els[i], &snap.els[j]);
            if intersection(&bbox(a), &bbox(b)) <= 0.0
                || is_ancestor(snap, i, j)
                || is_ancestor(snap, j, i)
            {
                continue;
            }
            let area: f64 = a
                .rects
                .iter()
                .flat_map(|ra| b.rects.iter().map(move |rb| intersection(ra, rb)))
                .sum();
            if area > OVERLAP_MIN_AREA {
                out.push((
                    "element-overlap",
                    Severity::Error,
                    i,
                    format!("overlaps {} ({}px²)", b.sel, r(area)),
                ));
            }
        }
    }
    out
}

// ---------------------------------------------------------- text-truncation

fn text_truncation(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for (i, e) in snap.els.iter().enumerate() {
        if !e.text {
            continue;
        }
        let mut parts = Vec::new();
        if e.ox == "hidden" && e.scroll_w > e.client_w + TRUNCATION_TOLERANCE {
            parts.push(format!(
                "scrollWidth={} > clientWidth={} (+{}px)",
                r(e.scroll_w),
                r(e.client_w),
                r(e.scroll_w - e.client_w)
            ));
        }
        if e.oy == "hidden" && e.scroll_h > e.client_h + TRUNCATION_TOLERANCE {
            parts.push(format!(
                "scrollHeight={} > clientHeight={} (+{}px)",
                r(e.scroll_h),
                r(e.client_h),
                r(e.scroll_h - e.client_h)
            ));
        }
        if !parts.is_empty() {
            out.push(("text-truncation", Severity::Warning, i, parts.join(", ")));
        }
    }
    out
}

// ------------------------------------------------------- touch-target-small

fn touch_target_small(snap: &Snapshot) -> Vec<Finding> {
    if snap.vw > TOUCH_MAX_VW {
        return Vec::new();
    }
    snap.els
        .iter()
        .enumerate()
        .filter(|(_, e)| e.interactive && e.has_area())
        .filter(|(_, e)| e.w < TOUCH_MIN - EPS || e.h < TOUCH_MIN - EPS)
        .map(|(i, e)| {
            (
                "touch-target-small",
                Severity::Warning,
                i,
                format!("{}x{} < {}x{}", r(e.w), r(e.h), TOUCH_MIN, TOUCH_MIN),
            )
        })
        .collect()
}

// ------------------------------------------------------------- low-contrast

type Rgba = [f64; 4];

/// Parses computed colors: `rgb(r, g, b)` / `rgba(r, g, b, a)`, comma or
/// space separated. Other color spaces (oklch, color(), ...) return None.
fn parse_color(s: &str) -> Option<Rgba> {
    let s = s.trim();
    let inner = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let nums: Vec<f64> = inner
        .split([',', ' ', '/'])
        .filter(|t| !t.is_empty())
        .map(|t| match t.strip_suffix('%') {
            Some(p) => p.parse::<f64>().map(|v| v / 100.0),
            None => t.parse::<f64>(),
        })
        .collect::<Result<_, _>>()
        .ok()?;
    match nums.as_slice() {
        [r, g, b] => Some([*r, *g, *b, 1.0]),
        [r, g, b, a] => Some([*r, *g, *b, *a]),
        _ => None,
    }
}

/// Source-over composite of `top` onto an opaque `bottom`.
fn blend(top: Rgba, bottom: Rgba) -> Rgba {
    let a = top[3];
    [
        top[0] * a + bottom[0] * (1.0 - a),
        top[1] * a + bottom[1] * (1.0 - a),
        top[2] * a + bottom[2] * (1.0 - a),
        1.0,
    ]
}

/// Opaque background behind element `i`: walks up the ancestors collecting
/// background layers until an opaque one (or the white canvas). Returns None
/// if a background-image or unparseable color is in the way (unknown backdrop).
fn effective_bg(snap: &Snapshot, i: usize) -> Option<Rgba> {
    let mut layers = Vec::new();
    for k in std::iter::once(i).chain(ancestors(snap, i)) {
        let e = &snap.els[k];
        if e.bg_img {
            return None;
        }
        let c = parse_color(&e.bg)?;
        if c[3] > 0.0 {
            layers.push(c);
        }
        if c[3] >= 1.0 {
            break;
        }
    }
    let base = [255.0, 255.0, 255.0, 1.0];
    Some(layers.into_iter().rev().fold(base, |acc, l| blend(l, acc)))
}

fn luminance(c: Rgba) -> f64 {
    let ch = |v: f64| {
        let v = v / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn hex(c: Rgba) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        c[0].round() as u8,
        c[1].round() as u8,
        c[2].round() as u8
    )
}

fn low_contrast(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for (i, e) in snap.els.iter().enumerate() {
        if !e.text || !e.has_area() {
            continue;
        }
        let (Some(fg), Some(bg)) = (parse_color(&e.color), effective_bg(snap, i)) else {
            continue;
        };
        if fg[3] <= 0.0 {
            continue; // transparent text (e.g. gradient-clipped headings)
        }
        let fg = blend(fg, bg);
        let large = e.font_size >= 24.0 || (e.font_weight >= 700 && e.font_size >= 19.0);
        let min = if large { 3.0 } else { 4.5 };
        let ratio = contrast_ratio(fg, bg);
        if ratio < min {
            out.push((
                "low-contrast",
                Severity::Error,
                i,
                format!(
                    "ratio={:.2} < {} (fg={} bg={})",
                    ratio,
                    min,
                    hex(fg),
                    hex(bg)
                ),
            ));
        }
    }
    out
}

// ---------------------------------------------------------- alignment-drift

/// Containers that lay their children out side by side in rows.
/// Baseline alignment is skipped: tops legitimately differ there and the
/// snapshot has no baselines to check against.
fn is_row_container(e: &El) -> bool {
    let rows = match e.display.as_str() {
        "flex" | "inline-flex" => e.flex_dir.starts_with("row"),
        "grid" | "inline-grid" => true,
        _ => false,
    };
    rows && !e.align_items.contains("baseline")
}

/// Splits items into visual rows: an item joins the current row when it
/// overlaps the row's first item vertically by more than half its height.
fn visual_rows(snap: &Snapshot, items: &[usize]) -> Vec<Vec<usize>> {
    let mut sorted = items.to_vec();
    sorted.sort_by(|&a, &b| snap.els[a].y.total_cmp(&snap.els[b].y));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let same_row = |a: &El, b: &El| {
        let overlap = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        overlap > 0.5 * a.h.min(b.h)
    };
    for i in sorted {
        match rows.last_mut() {
            Some(row) if same_row(&snap.els[row[0]], &snap.els[i]) => row.push(i),
            _ => rows.push(vec![i]),
        }
    }
    for row in &mut rows {
        row.sort_unstable(); // back to document order
    }
    rows
}

/// Flex-row/grid items in the same row whose top is 2–6px off a sibling while
/// none of their edges (top, center, bottom) lines up with any sibling.
/// Items aligned by center or bottom (different heights) are intentional.
fn alignment_drift(snap: &Snapshot) -> Vec<Finding> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); snap.els.len()];
    for (i, e) in snap.els.iter().enumerate() {
        // Absolutely positioned children are not flex/grid items.
        if let (Some(p), true) = (
            e.parent,
            e.has_area() && !matches!(e.pos.as_str(), "absolute" | "fixed"),
        ) {
            children[p].push(i);
        }
    }
    let edges = |e: &El| [e.y, e.y + e.h / 2.0, e.y + e.h];
    let aligned = |a: usize, b: usize| {
        let (ea, eb) = (edges(&snap.els[a]), edges(&snap.els[b]));
        ea.iter().zip(eb).any(|(x, y)| (x - y).abs() <= ALIGNED)
    };
    let mut out = Vec::new();
    for (p, kids) in children.iter().enumerate() {
        if kids.len() < 2 || !is_row_container(&snap.els[p]) {
            continue;
        }
        for row in visual_rows(snap, kids) {
            // Anchors: items aligned with at least one sibling (else the first).
            let mut anchors: Vec<usize> = row
                .iter()
                .copied()
                .filter(|&i| row.iter().any(|&j| j != i && aligned(i, j)))
                .collect();
            if anchors.is_empty() {
                anchors.push(row[0]);
            }
            for &i in row.iter().filter(|i| !anchors.contains(i)) {
                let nearest = anchors
                    .iter()
                    .map(|&j| (j, snap.els[i].y - snap.els[j].y))
                    .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
                let Some((j, d)) = nearest else { continue };
                if (DRIFT_MIN..=DRIFT_MAX).contains(&d.abs()) {
                    let sign = if d > 0.0 { "+" } else { "-" };
                    out.push((
                        "alignment-drift",
                        Severity::Warning,
                        i,
                        format!(
                            "top={} vs {} top={} ({}{}px)",
                            r(snap.els[i].y),
                            snap.els[j].sel,
                            r(snap.els[j].y),
                            sign,
                            r(d.abs())
                        ),
                    ));
                }
            }
        }
    }
    out
}

// --------------------------------------------------------- image-distortion

/// `<img>` stretched away from its natural aspect ratio. Only `object-fit:
/// fill` (the default) distorts; cover/contain/none/scale-down keep the ratio.
fn image_distortion(snap: &Snapshot) -> Vec<Finding> {
    let mut out = Vec::new();
    for (i, e) in snap.els.iter().enumerate() {
        let Some(img) = &e.img else { continue };
        if img.fit != "fill" || img.w <= 0.0 || img.h <= 0.0 || img.nat_w <= 0.0 || img.nat_h <= 0.0
        {
            continue;
        }
        let dev = (img.w / img.h) / (img.nat_w / img.nat_h) - 1.0;
        if dev.abs() > DISTORTION_MAX {
            out.push((
                "image-distortion",
                Severity::Error,
                i,
                format!(
                    "rendered={}x{} natural={}x{} (aspect {:+.0}%)",
                    r(img.w),
                    r(img.h),
                    r(img.nat_w),
                    r(img.nat_h),
                    dev * 100.0
                ),
            ));
        }
    }
    out
}

/// Rounds to at most one decimal and drops trailing `.0`.
fn r(v: f64) -> String {
    let v = (v * 10.0).round() / 10.0;
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Img;

    fn el(sel: &str, parent: Option<usize>, x: f64, y: f64, w: f64, h: f64) -> El {
        El {
            sel: sel.into(),
            tag: sel.split(['.', ' ', '#', ':']).next().unwrap_or("").into(),
            parent,
            x,
            y,
            w,
            h,
            rects: vec![[x, y, w, h]],
            ox: "visible".into(),
            oy: "visible".into(),
            color: "rgb(0, 0, 0)".into(),
            bg: "rgba(0, 0, 0, 0)".into(),
            font_size: 16.0,
            font_weight: 400,
            ..Default::default()
        }
    }

    fn snap(vw: f64, els: Vec<El>) -> Snapshot {
        Snapshot {
            vw,
            scroll_w: vw,
            els,
        }
    }

    fn page(vw: f64, mut rest: Vec<El>) -> Snapshot {
        let mut els = vec![
            el("html", None, 0.0, 0.0, vw, 800.0),
            el("body", Some(0), 0.0, 0.0, vw, 800.0),
        ];
        els.append(&mut rest);
        snap(vw, els)
    }

    fn rules(s: &Snapshot) -> Vec<(&'static str, String)> {
        evaluate(s, "390x844")
            .into_iter()
            .map(|i| (i.rule, i.selector))
            .collect()
    }

    #[test]
    fn overflow_reports_outermost_unclipped_only() {
        let mut s = page(
            390.0,
            vec![
                el("div.card", Some(1), 0.0, 0.0, 418.0, 100.0),
                el("div.card > p", Some(2), 0.0, 0.0, 418.0, 20.0),
            ],
        );
        s.scroll_w = 418.0;
        let issues = evaluate(&s, "390x844");
        let got: Vec<_> = issues
            .iter()
            .map(|i| (i.selector.as_str(), i.detail.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("html", "scrollWidth=418 exceeds viewport=390 (+28px)"),
                ("div.card", "right=418 exceeds viewport=390 (+28px)"),
            ]
        );
    }

    #[test]
    fn overflow_ignores_clipped_content() {
        let mut clip = el("div.carousel", Some(1), 0.0, 0.0, 390.0, 100.0);
        clip.ox = "hidden".into();
        let s = page(
            390.0,
            vec![clip, el("div.slide", Some(2), 390.0, 0.0, 390.0, 100.0)],
        );
        assert!(rules(&s).is_empty());
    }

    #[test]
    fn document_overflow_hidden_by_body() {
        let mut s = page(390.0, vec![]);
        s.els[1].ox = "hidden".into();
        s.scroll_w = 500.0;
        assert!(document_overflow(&s).is_none());
    }

    #[test]
    fn overlap_between_unrelated_elements() {
        let mut a = el("button.a", Some(1), 0.0, 0.0, 50.0, 50.0);
        a.interactive = true;
        let mut b = el("span.b", Some(1), 40.0, 40.0, 50.0, 50.0);
        b.text = true;
        let mut c = el("button.a > span", Some(2), 0.0, 0.0, 50.0, 50.0);
        c.text = true;
        let s = page(1440.0, vec![a, b, c]);
        let issues = evaluate(&s, "1440x900");
        let ov: Vec<_> = issues
            .iter()
            .filter(|i| i.rule == "element-overlap")
            .map(|i| (i.selector.as_str(), i.detail.as_str()))
            .collect();
        // a/c are parent-child: ignored. a∩b = 10x10, c∩b = 10x10.
        assert_eq!(
            ov,
            vec![
                ("button.a", "overlaps span.b (100px²)"),
                ("span.b", "overlaps button.a > span (100px²)"),
            ]
        );
    }

    #[test]
    fn overlap_below_threshold_or_between_wrapped_rects_is_ignored() {
        let mut a = el("a.x", Some(1), 0.0, 0.0, 10.0, 10.0);
        a.interactive = true;
        let mut b = el("a.y", Some(1), 8.0, 8.0, 10.0, 10.0); // 2x2 = 4px²
        b.interactive = true;
        // Wrapped inline link: bbox overlaps a.x but its line boxes don't.
        let mut w = el("a.w", Some(1), 0.0, 0.0, 100.0, 40.0);
        w.interactive = true;
        w.rects = vec![[50.0, 0.0, 50.0, 20.0], [0.0, 20.0, 5.0, 20.0]];
        let s = page(1440.0, vec![a, b, w]);
        assert!(rules(&s).is_empty());
    }

    #[test]
    fn truncation_needs_hidden_overflow_and_text() {
        let mut t = el("p.title", Some(1), 0.0, 0.0, 100.0, 20.0);
        t.text = true;
        t.ox = "hidden".into();
        t.client_w = 100.0;
        t.scroll_w = 101.0; // within tolerance
        let mut u = t.clone();
        u.sel = "p.long".into();
        u.scroll_w = 160.0;
        let mut v = u.clone();
        v.sel = "p.visible".into();
        v.ox = "visible".into();
        let s = page(1440.0, vec![t, u, v]);
        let issues = evaluate(&s, "1440x900");
        let tr: Vec<_> = issues
            .iter()
            .filter(|i| i.rule == "text-truncation")
            .map(|i| (i.selector.as_str(), i.detail.as_str()))
            .collect();
        assert_eq!(
            tr,
            vec![("p.long", "scrollWidth=160 > clientWidth=100 (+60px)")]
        );
    }

    #[test]
    fn touch_targets_only_on_narrow_viewports() {
        let mut a = el("a.icon", Some(1), 0.0, 0.0, 24.0, 24.0);
        a.interactive = true;
        let mut ok = el("button.big", Some(1), 0.0, 100.0, 44.0, 44.0);
        ok.interactive = true;
        let narrow = page(390.0, vec![a.clone(), ok.clone()]);
        assert_eq!(
            rules(&narrow),
            vec![("touch-target-small", "a.icon".to_string())]
        );
        let wide = page(1440.0, vec![a, ok]);
        assert!(rules(&wide).is_empty());
    }

    #[test]
    fn contrast_thresholds_and_bg_walk() {
        let mut body = el("body", Some(0), 0.0, 0.0, 1440.0, 800.0);
        body.bg = "rgb(255, 255, 255)".into();
        // #999 on white = 2.85: fails normal, fails large (3.0) too.
        let mut grey = el("p.grey", Some(1), 0.0, 0.0, 100.0, 20.0);
        grey.text = true;
        grey.color = "rgb(153, 153, 153)".into();
        // #777 on white = 4.48: fails normal text, passes large text.
        let mut small = el("p.small", Some(1), 0.0, 30.0, 100.0, 20.0);
        small.text = true;
        small.color = "rgb(119, 119, 119)".into();
        let mut large = el("h2.large", Some(1), 200.0, 0.0, 100.0, 30.0);
        large.text = true;
        large.color = small.color.clone();
        large.font_size = 24.0;
        let mut bold = el("b.bold", Some(1), 400.0, 0.0, 100.0, 20.0);
        bold.text = true;
        bold.color = small.color.clone();
        bold.font_size = 19.0;
        bold.font_weight = 700;
        // White text on a dark parent: passes.
        let mut dark = el("div.dark", Some(1), 0.0, 60.0, 100.0, 40.0);
        dark.bg = "rgb(20, 20, 20)".into();
        let mut light = el("span.light", Some(6), 0.0, 60.0, 100.0, 20.0);
        light.text = true;
        light.color = "rgb(255, 255, 255)".into();
        // Background image anywhere up the chain: unknown, skipped.
        let mut hero = el("div.hero", Some(1), 0.0, 120.0, 100.0, 40.0);
        hero.bg_img = true;
        let mut on_img = el("h1", Some(8), 0.0, 120.0, 100.0, 20.0);
        on_img.text = true;
        on_img.color = "rgb(250, 250, 250)".into();

        let s = snap(
            1440.0,
            vec![
                el("html", None, 0.0, 0.0, 1440.0, 800.0),
                body,
                grey,
                small,
                large,
                bold,
                dark,
                light,
                hero,
                on_img,
            ],
        );
        let issues = evaluate(&s, "1440x900");
        let got: Vec<_> = issues
            .iter()
            .map(|i| (i.selector.as_str(), i.detail.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("p.grey", "ratio=2.85 < 4.5 (fg=#999999 bg=#ffffff)"),
                ("p.small", "ratio=4.48 < 4.5 (fg=#777777 bg=#ffffff)"),
            ]
        );
    }

    #[test]
    fn contrast_blends_translucent_layers() {
        // 50% black over white = #808080.
        let mut p = el("p", Some(1), 0.0, 0.0, 100.0, 20.0);
        p.text = true;
        p.bg = "rgba(0, 0, 0, 0.5)".into();
        p.color = "rgb(128, 128, 128)".into();
        let s = page(1440.0, vec![p]);
        let issues = evaluate(&s, "1440x900");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].detail, "ratio=1.01 < 4.5 (fg=#808080 bg=#808080)");
    }

    #[test]
    fn parses_computed_colors() {
        assert_eq!(parse_color("rgb(1, 2, 3)"), Some([1.0, 2.0, 3.0, 1.0]));
        assert_eq!(
            parse_color("rgba(1, 2, 3, 0.5)"),
            Some([1.0, 2.0, 3.0, 0.5])
        );
        assert_eq!(parse_color("rgb(1 2 3 / 50%)"), Some([1.0, 2.0, 3.0, 0.5]));
        assert_eq!(parse_color("oklch(0.5 0.1 200)"), None);
    }

    /// Flex/grid container `div.row` (index 2) with the given children (x, y, w, h).
    fn row_page(display: &str, kids: &[(f64, f64, f64, f64)]) -> Snapshot {
        let mut row = el("div.row", Some(1), 0.0, 0.0, 1000.0, 200.0);
        row.display = display.into();
        row.flex_dir = "row".into();
        row.align_items = "normal".into();
        let mut els = vec![row];
        for (k, &(x, y, w, h)) in kids.iter().enumerate() {
            els.push(el(&format!("div.item{k}"), Some(2), x, y, w, h));
        }
        page(1440.0, els)
    }

    fn drift(s: &Snapshot) -> Vec<(String, String)> {
        evaluate(s, "1440x900")
            .into_iter()
            .filter(|i| i.rule == "alignment-drift")
            .map(|i| (i.selector, i.detail))
            .collect()
    }

    #[test]
    fn drift_flags_item_a_few_px_off_its_row() {
        let s = row_page(
            "flex",
            &[
                (0.0, 100.0, 80.0, 40.0),
                (100.0, 100.0, 80.0, 40.0),
                (200.0, 103.0, 80.0, 40.0),
            ],
        );
        assert_eq!(
            drift(&s),
            vec![(
                "div.item2".into(),
                "top=103 vs div.item0 top=100 (+3px)".into()
            )]
        );
        // Two items, neither aligned: the later one is reported, once.
        let s = row_page(
            "grid",
            &[(0.0, 100.0, 80.0, 40.0), (100.0, 96.0, 80.0, 40.0)],
        );
        assert_eq!(
            drift(&s),
            vec![(
                "div.item1".into(),
                "top=96 vs div.item0 top=100 (-4px)".into()
            )]
        );
    }

    #[test]
    fn drift_ignores_intentional_or_large_offsets() {
        // Center-aligned items of different heights: tops differ by 4, centers match.
        let centered = row_page(
            "flex",
            &[(0.0, 100.0, 40.0, 40.0), (50.0, 104.0, 40.0, 32.0)],
        );
        // Bottom-aligned.
        let bottom = row_page(
            "flex",
            &[(0.0, 100.0, 40.0, 40.0), (50.0, 105.0, 40.0, 35.0)],
        );
        // Within tolerance, and beyond the drift range.
        let tiny = row_page(
            "flex",
            &[(0.0, 100.0, 40.0, 40.0), (50.0, 101.0, 40.0, 40.0)],
        );
        let large = row_page(
            "flex",
            &[(0.0, 100.0, 40.0, 40.0), (50.0, 110.0, 40.0, 40.0)],
        );
        // Different rows of a wrapping container.
        let wrapped = row_page(
            "flex",
            &[(0.0, 100.0, 40.0, 40.0), (0.0, 144.0, 40.0, 40.0)],
        );
        for s in [centered, bottom, tiny, large, wrapped] {
            assert!(drift(&s).is_empty());
        }
        let offset = [(0.0, 100.0, 40.0, 40.0), (50.0, 103.0, 40.0, 40.0)];
        // Not a row container: block, flex column, baseline alignment.
        let block = row_page("block", &offset);
        let mut column = row_page("flex", &offset);
        column.els[2].flex_dir = "column".into();
        let mut baseline = row_page("flex", &offset);
        baseline.els[2].align_items = "baseline".into();
        // Absolutely positioned child is out of flow.
        let mut abs = row_page("flex", &offset);
        abs.els[4].pos = "absolute".into();
        for s in [block, column, baseline, abs] {
            assert!(drift(&s).is_empty());
        }
    }

    fn img(sel: &str, w: f64, h: f64, nat_w: f64, nat_h: f64, fit: &str) -> El {
        let mut e = el(sel, Some(1), 0.0, 0.0, w, h);
        e.img = Some(Img {
            nat_w,
            nat_h,
            w,
            h,
            fit: fit.into(),
        });
        e
    }

    #[test]
    fn image_distortion_compares_aspect_ratios() {
        let s = page(
            1440.0,
            vec![
                img("img.stretched", 200.0, 50.0, 100.0, 100.0, "fill"),
                img("img.squashed", 100.0, 150.0, 100.0, 100.0, "fill"),
                img("img.scaled", 50.0, 50.0, 100.0, 100.0, "fill"),
                img("img.slight", 115.0, 100.0, 100.0, 100.0, "fill"),
                img("img.cover", 200.0, 50.0, 100.0, 100.0, "cover"),
                img("img.contain", 200.0, 50.0, 100.0, 100.0, "contain"),
                img("img.broken", 200.0, 50.0, 0.0, 0.0, "fill"),
            ],
        );
        let got: Vec<_> = evaluate(&s, "1440x900")
            .into_iter()
            .filter(|i| i.rule == "image-distortion")
            .map(|i| (i.selector, i.detail))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "img.stretched".to_string(),
                    "rendered=200x50 natural=100x100 (aspect +300%)".to_string()
                ),
                (
                    "img.squashed".to_string(),
                    "rendered=100x150 natural=100x100 (aspect -33%)".to_string()
                ),
            ]
        );
    }
}
