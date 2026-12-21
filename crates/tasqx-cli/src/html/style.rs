//! The page's stylesheet.

/// The page's static styles; the colour tokens come from [`palette`]. Soft
/// tints are mixed from the role colours here, so they follow the scheme.
pub(super) const CSS: &str = r#":root{--accent-soft:color-mix(in srgb,var(--accent) 16%,var(--surface));--good-soft:color-mix(in srgb,var(--good) 14%,var(--surface));
--warn-soft:color-mix(in srgb,var(--warn) 14%,var(--surface));--danger-soft:color-mix(in srgb,var(--danger) 14%,var(--surface));
--c-add:color-mix(in srgb,var(--muted) 70%,var(--surface));--c-done:var(--accent);--c-net:var(--fg);--c-backlog:var(--muted);--c-backlog-fill:var(--sunken)}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,Helvetica,Arial,sans-serif;-webkit-text-size-adjust:100%}
.mono,.tid,code{font-family:ui-monospace,"SF Mono","Cascadia Code",Consolas,monospace}
.mval,.tid,.delta,td,.count{font-variant-numeric:tabular-nums}
code{font-size:.92em}
.wrap{max-width:1120px;margin-inline:auto;padding-inline:clamp(16px,3vw,32px);padding-bottom:40px}
.vh{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap}
:root:not(.js) .needs-js{display:none}
[hidden]{display:none!important}
:focus-visible{outline:2px solid var(--accent);outline-offset:2px;border-radius:2px}
button{font:inherit;color:inherit}
h1{font-size:18px;margin:0;font-weight:700;letter-spacing:-.01em}
h1 span{font-weight:400;color:var(--muted)}
h2{font-size:15px;margin:0;font-weight:650}
h3{font-size:12px;margin:0 0 8px;font-weight:600;text-transform:uppercase;letter-spacing:.06em;color:var(--muted)}
.sub{margin:2px 0 12px;color:var(--muted);font-size:13px}
section{border-top:1px solid var(--line);padding-top:16px;margin-top:28px}
.top{display:flex;flex-wrap:wrap;gap:12px 24px;align-items:center;justify-content:space-between;padding-block:18px 12px}
.win{margin:2px 0 0;color:var(--muted);font-size:13px}
.controls{display:flex;flex-wrap:wrap;gap:8px 16px;align-items:center}
.btn{background:var(--surface);border:1px solid var(--line-strong);border-radius:6px;padding:4px 10px;font-size:13px;cursor:pointer}
.btn:hover{border-color:var(--accent)}
.tog{display:inline-flex;gap:6px;align-items:center;font-size:13px;color:var(--muted)}
.tog input{accent-color:var(--accent);margin:0}
.scopebar{display:flex;flex-wrap:wrap;gap:8px;align-items:center;font-size:13px;color:var(--muted);padding-bottom:4px}
.chip{display:inline-flex;align-items:center;gap:4px;border:1px solid var(--line-strong);border-radius:999px;padding:1px 10px;font-size:13px;background:var(--surface);color:var(--fg);cursor:pointer;line-height:1.6}
.chip.on{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.chip.scoped{background:var(--accent-soft);border-color:var(--accent);cursor:default}
.chip.scoped button{background:none;border:0;padding:0 0 0 2px;cursor:pointer;font-size:15px;line-height:1}
.lede{font-size:clamp(17px,2.2vw,21px);line-height:1.4;margin:14px 0 18px;max-width:62ch;font-weight:500}
.band{display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:1px;border-block:1px solid var(--line);overflow:hidden}
.metric{padding:12px 14px 10px;box-shadow:1px 0 0 var(--line),0 1px 0 var(--line)}
.mlabel{font-size:12px;color:var(--muted);text-transform:uppercase;letter-spacing:.06em;font-weight:600}
.mval{font-size:28px;font-weight:650;line-height:1.15;margin-top:2px}
.mval small{font-size:13px;font-weight:500;color:var(--muted);margin-left:6px}
.mdelta{font-size:12px;color:var(--muted);margin-top:2px;min-height:20px}
.delta,.rt{display:inline-block;padding:0 6px;border-radius:3px;font-weight:600;font-size:12px;line-height:18px;border:1px solid transparent}
.good{color:var(--good);background:var(--good-soft)}
.warn{color:var(--warn);background:var(--warn-soft);border-style:dashed!important;border-color:currentColor!important}
.bad{color:var(--danger);background:var(--danger-soft);border-color:currentColor!important;font-weight:800}
.flat{color:var(--muted);background:var(--sunken)}
.spark{display:block;width:100%;height:28px;margin-top:6px;overflow:visible}
.spark .ln{fill:none;stroke:var(--muted);stroke-width:1.5}
.spark .zero{stroke:var(--line-strong);stroke-width:1}
.hl{fill:var(--accent-soft)}
.storeline{font-size:12px;color:var(--muted);margin:8px 0 0}
.su{display:grid;grid-template-columns:repeat(auto-fit,minmax(250px,1fr));gap:20px 28px}
.rows{list-style:none;margin:0;padding:0}
.rows li{border-left:3px solid var(--line-strong);padding:2px 0 2px 9px;margin-bottom:8px;font-size:14px;line-height:1.35;overflow-wrap:anywhere}
.rows li.st-done{border-color:var(--good)}
.rows li.st-active{border-color:var(--accent)}
.rows li.st-blocked{border-color:var(--danger);border-left-style:double;border-left-width:5px}
.rows li.st-over{border-color:var(--warn);border-left-style:dashed}
.rows .meta{display:block;font-size:12px;color:var(--muted);margin-top:1px}
.rows .meta b{font-weight:600;color:var(--fg)}
.rows .more{border:0;padding-left:12px;font-size:12px;color:var(--muted)}
.tid{background:none;border:0;padding:0;color:var(--accent);font-size:13px;font-weight:600;cursor:pointer;text-decoration:underline;text-decoration-color:transparent;text-underline-offset:2px}
.tid:hover{text-decoration-color:currentColor}
.count{font-weight:600;color:var(--fg);margin-left:4px}
.empty{font-size:13px;color:var(--muted);margin:0}
.redact{color:var(--muted);font-style:italic}
.scroll{overflow-x:auto;-webkit-overflow-scrolling:touch}
table{border-collapse:collapse;width:100%;min-width:560px;font-size:14px}
th,td{padding:6px 10px;text-align:right;border-bottom:1px solid var(--line);white-space:nowrap}
th:first-child,td:first-child{text-align:left;padding-left:8px}
thead th{font-size:12px;font-weight:600;color:var(--muted);border-bottom-color:var(--line-strong);vertical-align:bottom}
tbody tr[data-p]{cursor:pointer}
tbody tr:hover{background:var(--sunken)}
tbody tr.sel{background:var(--accent-soft);box-shadow:inset 3px 0 0 var(--accent)}
tfoot td{font-weight:600;border-bottom:0;border-top:1px solid var(--line-strong)}
.plink{background:none;border:0;padding:0;font-weight:600;cursor:pointer;color:var(--fg)}
.dz{color:var(--muted)}
.rt{min-width:3.6em;text-align:center;font-size:13px}
td .delta{margin-left:6px;font-size:11px;line-height:16px}
.od{color:var(--danger);font-weight:700}
.out{display:grid;grid-template-columns:minmax(0,1.6fr) minmax(0,1fr);gap:24px 32px}
.bars{display:grid;grid-template-columns:auto minmax(60px,1fr) auto;gap:6px 10px;align-items:center;font-size:13px}
.bars .lab{color:var(--muted);white-space:nowrap}
.bars .lab.target{color:var(--fg);font-weight:600}
.bar{height:12px;background:var(--sunken);border-radius:2px;overflow:hidden}
.bar i{display:block;height:100%;background:var(--c-add)}
.bar i.target{background:var(--good)}
.bar i.over{background:repeating-linear-gradient(135deg,var(--warn) 0 3px,transparent 3px 6px)}
.bar i.way{background:var(--danger)}
.bars .n{text-align:right;min-width:5.5em}
.ostats{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:1px;background:var(--line);border-block:1px solid var(--line)}
.ostats>div{background:var(--bg);padding:8px 10px}
.ostats .mval{font-size:22px}
.olist{margin-top:12px}
.legend{display:flex;flex-wrap:wrap;gap:4px 16px;font-size:12px;color:var(--muted);margin:0 0 6px;padding:0;list-style:none}
.legend i{display:inline-block;width:10px;height:10px;margin-right:5px;vertical-align:-1px;border-radius:2px}
.legend .k-add{background:var(--c-add)}.legend .k-done{background:var(--c-done)}
.legend .k-net{background:var(--c-net);height:2px;width:14px;vertical-align:3px}
.legend .k-bl{background:var(--c-backlog);height:2px;width:14px;vertical-align:3px}
.legend .k-hl{background:var(--accent-soft);border:1px solid var(--line-strong)}
.chart{display:block;width:100%;height:auto;max-width:100%}
.cn{display:none}
.chart .ax{font-size:11px;fill:var(--muted)}
.chart .lane{font-size:11px;fill:var(--fg);font-weight:600;stroke:var(--bg);stroke-width:3px;paint-order:stroke;stroke-linejoin:round}
.chart .grid{stroke:var(--line);stroke-width:1}
.chart .zero{stroke:var(--line-strong);stroke-width:1}
.chart .add{fill:var(--c-add)}.chart .done{fill:var(--c-done)}
.chart .net{fill:none;stroke:var(--c-net);stroke-width:1.75}
.chart .netd{fill:var(--bg);stroke:var(--c-net);stroke-width:1.5}
.chart .bl{fill:none;stroke:var(--c-backlog);stroke-width:2}
.chart .bla{fill:var(--c-backlog-fill)}
.sbar{display:flex;flex-wrap:wrap;gap:8px}
.sbar input,.sbar select{font:inherit;font-size:14px;color:var(--fg);background:var(--surface);border:1px solid var(--line-strong);border-radius:6px;padding:6px 10px}
.sbar input{flex:1 1 220px;min-width:0}
.hits{list-style:none;margin:8px 0 0;padding:0;border-top:1px solid var(--line)}
.hits li{border-bottom:1px solid var(--line)}
.hit{display:flex;gap:10px;align-items:baseline;width:100%;text-align:left;background:none;border:0;padding:7px 4px;cursor:pointer;font-size:14px}
.hit:hover{background:var(--sunken)}
.hit .tid{flex:none;min-width:3.6em}
.hit .ttl{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.hit .pj{flex:none;font-size:12px;color:var(--muted)}
.st{flex:none;display:inline-block;font-size:11px;font-weight:600;border-radius:3px;padding:0 6px;line-height:18px}
.st.done{color:var(--good);background:var(--good-soft)}
.st.active{color:var(--accent);background:var(--accent-soft)}
.st.blocked{color:var(--danger);background:var(--danger-soft);border:1px solid currentColor}
.st.pending,.st.backlog{color:var(--muted);background:var(--sunken)}
.st.cancelled{color:var(--muted);border:1px solid var(--line-strong);text-decoration:line-through}
dialog{margin:0;position:fixed;width:min(560px,calc(100vw - 32px));max-height:min(70vh,560px);overflow:auto;background:var(--surface);color:var(--fg);border:1px solid var(--line-strong);border-radius:8px;padding:14px 16px 16px;box-shadow:0 10px 30px var(--shadow)}
dialog::backdrop{background:transparent}
.dhead{display:flex;gap:10px;align-items:flex-start}
.dhead h2{flex:1;font-size:16px;line-height:1.35;overflow-wrap:anywhere}
.x{background:none;border:1px solid var(--line-strong);border-radius:6px;cursor:pointer;padding:0 8px;font-size:16px;line-height:24px}
dl.facts{display:grid;grid-template-columns:auto 1fr;gap:3px 14px;margin:12px 0;font-size:13px}
dl.facts dt{color:var(--muted)}dl.facts dd{margin:0}
.dsec{margin-top:12px;font-size:13px}
.dsec ul{list-style:none;margin:4px 0 0;padding:0}
.dsec li{padding:3px 0;border-bottom:1px solid var(--line);display:flex;gap:8px;align-items:baseline}
.dsec li span.t{flex:1;min-width:0;overflow-wrap:anywhere}
.note{white-space:pre-wrap}
.triage{font-size:12px;color:var(--muted);margin:6px 0 0}
footer{margin-top:36px;border-top:1px solid var(--line);padding-top:12px;font-size:12px;color:var(--muted)}
@media (max-width:720px){.out{grid-template-columns:1fr}}
@media (max-width:600px){.cw{display:none}.cn{display:block}}
@media (prefers-reduced-motion:no-preference){.chip,.btn,.hit,tbody tr{transition:background-color .12s,border-color .12s}}
@media print{
body{font-size:11px;-webkit-print-color-adjust:exact;print-color-adjust:exact}
.wrap{max-width:none;padding-inline:0}
.controls,#search,dialog,.scopebar,.more,.spark,.cn,.olist,.storeline{display:none!important}
.su{grid-template-columns:repeat(4,minmax(0,1fr));gap:8px 14px}.rows .meta{font-size:9px}
.cw{display:block!important}
.scroll{overflow:visible}
table{min-width:0;font-size:10px}th,td{padding:2px 6px}
section{margin-top:12px;padding-top:6px;break-inside:avoid}
.mval{font-size:18px}.lede{font-size:14px;margin:8px 0}
.rows li{font-size:10px;margin-bottom:3px}
.chart{max-height:200px;width:auto}
tbody tr.sel{box-shadow:none}
@page{margin:12mm}
}
"#;
