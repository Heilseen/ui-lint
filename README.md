# ui-lint

Rust CLI for AI agents to audit a web page's layout, element collisions, overflow and WCAG contrast without screenshots or vision tokens. It loads the page in headless Chrome over CDP, reads geometry and computed styles from the DOM, and reports each issue as one line of JSON with a CSS selector and concrete numbers.

## Example

Output of `ui-lint http://localhost:8000/broken.html --viewports 390x844 --pretty`, run against [`tests/fixtures/broken.html`](tests/fixtures/broken.html) served locally:

```json
{
  "url": "http://localhost:8000/broken.html",
  "summary": {
    "errors": 5,
    "warnings": 3
  },
  "issues": [
    {
      "viewport": "390x844",
      "rule": "horizontal-overflow",
      "severity": "error",
      "selector": "html",
      "detail": "scrollWidth=434 exceeds viewport=390 (+44px)"
    },
    {
      "viewport": "390x844",
      "rule": "horizontal-overflow",
      "severity": "error",
      "selector": "section.hero > div.card",
      "detail": "right=434 exceeds viewport=390 (+44px)"
    },
    {
      "viewport": "390x844",
      "rule": "element-overlap",
      "severity": "error",
      "selector": "p.label",
      "detail": "overlaps span.badge (74.7px²)"
    },
    {
      "viewport": "390x844",
      "rule": "text-truncation",
      "severity": "warning",
      "selector": "p.clip",
      "detail": "scrollWidth=302 > clientWidth=120 (+182px)"
    },
    {
      "viewport": "390x844",
      "rule": "touch-target-small",
      "severity": "warning",
      "selector": "a.icon",
      "detail": "24x24 < 44x44"
    },
    {
      "viewport": "390x844",
      "rule": "low-contrast",
      "severity": "error",
      "selector": "p.muted",
      "detail": "ratio=2.32 < 4.5 (fg=#aaaaaa bg=#ffffff)"
    },
    {
      "viewport": "390x844",
      "rule": "alignment-drift",
      "severity": "warning",
      "selector": "div.toolbar > div.drift",
      "detail": "top=219 vs div.toolbar > div:nth-of-type(1) top=216 (+3px)"
    },
    {
      "viewport": "390x844",
      "rule": "image-distortion",
      "severity": "error",
      "selector": "img.stretched",
      "detail": "rendered=200x50 natural=100x100 (aspect +300%)"
    }
  ]
}
```

Without `--pretty` the same report is printed as a single compact JSON line.

## Usage

Requires a Rust toolchain and an installed Chrome or Chromium. The browser is auto-detected; set `CHROME=/path/to/chrome` to choose one.

```bash
cargo build --release
```

```bash
./target/release/ui-lint http://localhost:3000 --viewports 390x844,1440x900 --format json
```

| Flag | Default | Description |
|------|---------|-------------|
| `--viewports` | `390x844,1440x900` | Comma-separated `WIDTHxHEIGHT` list. The page is loaded and checked once per viewport. |
| `--format` | `json` | `json` or `text` (one issue per line). |
| `--pretty` | off | Pretty-print JSON output. |

Exit codes:

- `0`: no issues with severity `error`.
- `1`: at least one issue with severity `error`.
- `2`: the tool itself failed, for example an invalid argument, no browser found, or an unreachable URL. A JSON object with `error` and `hint` is printed on stderr.

`ui-lint mcp` runs an MCP server on stdio with one tool, `audit_url` (`url`, optional `viewports`), which returns the same JSON report.

## Rules

Defined in [`src/rules.rs`](src/rules.rs) and evaluated at every viewport.

| Rule | Severity | Checks |
|------|----------|--------|
| `horizontal-overflow` | error | The document scrolls horizontally, or an element's right edge passes the viewport and no ancestor clips it. Only the outermost overflowing element is reported. |
| `element-overlap` | error | Interactive or text elements that are not ancestor and descendant, and whose boxes intersect by more than 4px². |
| `text-truncation` | warning | Text in an element with `overflow: hidden` where `scrollWidth`/`scrollHeight` exceeds `clientWidth`/`clientHeight` by more than 1px. |
| `touch-target-small` | warning | On viewports 480px wide or narrower: `a`, `button`, `input`, `select` and `[role=button]` smaller than 44x44px. |
| `low-contrast` | error | WCAG contrast of text against its effective background below 4.5:1, or 3:1 for text that is 24px or larger, or bold and 19px or larger. Skipped over background images. |
| `alignment-drift` | warning | Children of a flex row or grid in the same visual row whose top is 2 to 6px off a sibling while no edge (top, center or bottom) lines up with any sibling. |
| `image-distortion` | error | `<img>` with `object-fit: fill` whose rendered aspect ratio differs by more than 15% from its natural aspect ratio. |

## Development

```bash
cargo test
```

```bash
cargo clippy --all-targets -- -D warnings
```

## License

MIT. See [LICENSE](LICENSE).
