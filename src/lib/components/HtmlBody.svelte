<script>
  /**
   * HTML mail in a sandboxed frame (PLAN §4.5). `sandbox="allow-same-origin"`
   * and nothing else — never allow-scripts: the frame runs no code, and the
   * same origin is what lets this parent measure it and catch its clicks.
   * The document starts with its own CSP: no network at all except the
   * pictures the person allowed. Mail HTML assumes white, so the frame is
   * paper in both themes; the colours come from the tokens on <html>.
   */
  import { onMount, tick } from "svelte";
  import { parseMailto } from "../mail.js";

  let { html = "", pictures = false, openLink = () => {}, mailto = () => {} } = $props();

  let frame = $state(null);
  let height = $state(0);
  let ro = null;

  const token = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

  // With pictures off the CSP blocks them anyway; swapping their src for a
  // blank keeps the layout (no broken-image glyphs) until "Show" is pressed.
  // A blank of the declared size keeps the layout; without a size the
  // picture is hidden (a 1×1 blank stretched to width would be a square).
  const blank = (w, h) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"/>`)}`;
  const blanked = (h) =>
    String(h).replace(/<img\b[^>]*>/gi, (tag) => {
      if (!/\ssrc\s*=\s*["']?\s*https?:/i.test(tag)) return tag;
      const w = tag.match(/\swidth\s*=\s*["']?(\d+)/i)?.[1];
      const hh = tag.match(/\sheight\s*=\s*["']?(\d+)/i)?.[1];
      const t = tag.replace(/\ssrcset\s*=\s*(["'])[^"']*\1/gi, "");
      if (w && hh) return t.replace(/\ssrc\s*=\s*(["'])\s*https?:[^"']*\1/i, ` src="${blank(w, hh)}"`);
      return t.replace(/\ssrc\s*=\s*(["'])\s*https?:[^"']*\1/i, ` src="${blank(1, 1)}" hidden`);
    });
  const doc = $derived.by(() => {
    const img = pictures ? "img-src data: https: http:" : "img-src data:";
    const body = pictures ? html : blanked(html);
    const csp = `default-src 'none'; style-src 'unsafe-inline'; ${img}; font-src data:`;
    // paper and ink from the neutral scale (the same in both schemes); the
    // frame can load no font (font-src data:), so the system face stands in;
    // links keep the browser's own blue — mail HTML assumes white anyway
    const paper = token("--neutral-0") || "#fff";
    const ink = token("--neutral-900") || "#111";
    const font = "system-ui, sans-serif";
    const pad = token("--space-md") || "16px";
    return (
      `<!doctype html><html><head>` +
      `<meta http-equiv="Content-Security-Policy" content="${csp}">` +
      `<meta charset="utf-8">` +
      `<style>` +
      `html{color-scheme:light;background:${paper}}` +
      `body{margin:0;padding:${pad};background:${paper};color:${ink};font-family:${font};font-size:15px;line-height:1.5;overflow-wrap:anywhere}` +
      `img{max-width:100%;height:auto}table{max-width:100%}pre{white-space:pre-wrap}` +
      `blockquote{margin:0 0 0 .5em;padding-left:.75em;border-left:2px solid #ccc}` +
      `</style></head><body>${body}</body></html>`
    );
  });

  function measure() {
    const d = frame?.contentDocument;
    if (!d || !d.documentElement) return;
    const h = Math.max(d.documentElement.scrollHeight, d.body ? d.body.scrollHeight : 0);
    if (h && h !== height) height = h;
  }

  function wire() {
    const d = frame?.contentDocument;
    if (!d) return;
    ro?.disconnect();
    // same origin: clicks inside the frame are ours to decide on
    const onClick = (e) => {
      const a = e.target?.closest?.("a[href]");
      e.preventDefault();
      if (!a || e.type === "auxclick") return;
      const href = String(a.getAttribute("href") || "").trim();
      if (/^https?:\/\//i.test(href)) openLink(href);
      else if (/^mailto:/i.test(href)) mailto(parseMailto(href));
      // anything else (javascript:, file:, relative) does nothing
    };
    d.addEventListener("click", onClick, true);
    d.addEventListener("auxclick", onClick, true);
    d.addEventListener("submit", (e) => e.preventDefault(), true);
    d.addEventListener("keydown", (e) => e.key === "Enter" && e.preventDefault(), true);
    measure();
    if (typeof ResizeObserver !== "undefined" && d.documentElement) {
      ro = new ResizeObserver(measure);
      ro.observe(d.documentElement);
      if (d.body) ro.observe(d.body);
    }
    // pictures take their height when they have loaded
    for (const img of d.images) img.addEventListener("load", measure);
  }

  onMount(() => () => ro?.disconnect());
  $effect(() => {
    void doc;
    height = 0;
    tick().then(measure);
  });
</script>

<div class="paper">
  <iframe
    bind:this={frame}
    class="paper__frame"
    sandbox="allow-same-origin"
    referrerpolicy="no-referrer"
    title="The message"
    srcdoc={doc}
    style:height={height ? `${height}px` : undefined}
    onload={wire}
  ></iframe>
</div>
