// Injected by ui-lint. Extracts facts only; all decisions are made in Rust (rules.rs).
// Must evaluate to a Promise resolving to a `Snapshot` (see types.rs).
(async () => {
  if (document.readyState !== "complete") {
    await new Promise((r) => addEventListener("load", r, { once: true }));
  }
  if (document.fonts) await document.fonts.ready;
  scrollTo(0, 0);

  const SKIP = new Set(["HEAD", "SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "META", "LINK", "TITLE", "BR", "WBR"]);
  const INTERACTIVE = "a, button, input, select, [role=button]";
  const IDENT = /^-?[_a-zA-Z][_a-zA-Z0-9-]*$/;
  const sx = scrollX, sy = scrollY;

  const visible = (el) =>
    el.checkVisibility ? el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) : true;

  // Short, readable selector: up to 3 levels, stops at an #id.
  const part = (el) => {
    if (el.id && IDENT.test(el.id)) return "#" + el.id;
    let s = el.tagName.toLowerCase();
    const cls = [...el.classList].filter((c) => IDENT.test(c)).slice(0, 2);
    if (cls.length) s += "." + cls.join(".");
    const p = el.parentElement;
    if (p && p !== document.documentElement) {
      const same = [...p.children].filter((c) => c.tagName === el.tagName && (!cls.length || cls.every((k) => c.classList.contains(k))));
      if (same.length > 1) s += `:nth-of-type(${[...p.children].filter((c) => c.tagName === el.tagName).indexOf(el) + 1})`;
    }
    return s;
  };
  const selector = (el) => {
    const parts = [];
    for (let e = el; e && parts.length < 3; e = e.parentElement) {
      const root = e === document.body || e === document.documentElement;
      if (root && parts.length) break; // "body > x" adds tokens, not precision
      const p = part(e);
      parts.unshift(p);
      if (p.startsWith("#") || root) break;
    }
    return parts.join(" > ");
  };

  const px = (v) => parseFloat(v) || 0;
  const imgInfo = (el, r, cs) => {
    if (el.tagName !== "IMG" || !el.complete || !el.naturalWidth || !el.naturalHeight) return null;
    const padX = px(cs.paddingLeft) + px(cs.paddingRight) + px(cs.borderLeftWidth) + px(cs.borderRightWidth);
    const padY = px(cs.paddingTop) + px(cs.paddingBottom) + px(cs.borderTopWidth) + px(cs.borderBottomWidth);
    return { nat_w: el.naturalWidth, nat_h: el.naturalHeight, w: r.width - padX, h: r.height - padY, fit: cs.objectFit };
  };

  const index = new Map();
  const els = [];
  for (const el of document.documentElement.querySelectorAll("*")) {
    if (SKIP.has(el.tagName) || el.closest("svg") !== null && el.tagName.toLowerCase() !== "svg") continue;
    if (!visible(el)) continue;

    let parent = null;
    for (let p = el.parentElement; p; p = p.parentElement) {
      if (index.has(p)) { parent = index.get(p); break; }
    }

    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    const text = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim() !== "");
    index.set(el, els.length);
    els.push({
      sel: selector(el),
      tag: el.tagName.toLowerCase(),
      parent,
      x: r.left + sx, y: r.top + sy, w: r.width, h: r.height,
      rects: [...el.getClientRects()].map((c) => [c.left + sx, c.top + sy, c.width, c.height]),
      interactive: el.matches(INTERACTIVE),
      text,
      ox: cs.overflowX, oy: cs.overflowY,
      scroll_w: el.scrollWidth, scroll_h: el.scrollHeight,
      client_w: el.clientWidth, client_h: el.clientHeight,
      color: cs.color, bg: cs.backgroundColor, bg_img: cs.backgroundImage !== "none",
      font_size: parseFloat(cs.fontSize) || 0,
      font_weight: parseInt(cs.fontWeight, 10) || 400,
      display: cs.display, flex_dir: cs.flexDirection, align_items: cs.alignItems, pos: cs.position,
      img: imgInfo(el, r, cs),
    });
  }

  const root = document.scrollingElement || document.documentElement;
  return { vw: document.documentElement.clientWidth, scroll_w: root.scrollWidth, els };
})()
