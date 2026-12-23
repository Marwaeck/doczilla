// Ansichten für die einzelnen Dateitypen. Jede liefert {node, close?, find?}.
import { debounce, h, icon, moment, number, size, tool, typeIcon } from './dom.js';
import { api, shell, url } from './store.js';

export function viewFor(tab) {
  const view = { node: h('div.view', h('div.empty', { hidden: true })) };
  let closed = false;
  view.close = () => { closed = true; view.inner?.close?.(); };
  view.find = () => view.inner?.find?.();
  const wait = setTimeout(() => view.node.replaceChildren(h('div.empty', icon('loading'), ' Wird geladen …')), 250);
  (async () => {
    let data;
    try { data = await window.__TAURI__.core.invoke('api', { command: 'preview', args: { id: tab.id, attachment: tab.index ?? null } }); } catch (error) { data = { type: 'none', reason: String(error) }; }
    clearTimeout(wait);
    if (closed) return;
    view.inner = await render(data, tab);
    if (closed) return view.inner.close?.();
    view.node.replaceChildren(...view.inner.nodes);
    view.inner.ready?.();
  })();
  return view;
}

async function render(data, tab) {
  try {
    switch (data.type) {
      case 'pdf': return await pdf(url(data.url), tab);
      case 'mail': return mail(data, tab);
      case 'image': return picture(url(data.url));
      case 'quicklook': return picture(url(`thumb/${tab.id}/1600`), 'Diese Vorschau stammt von macOS und zeigt die erste Seite.', tab);
      case 'text': return source(data);
      case 'markdown': return paper(data.html);
      case 'html': return paper(data.html);
      case 'docx': return await word(url(data.url), tab);
      case 'table': return table(data.sheets);
      case 'slides': return slides(data, tab);
      case 'archive': return archive(data.entries);
      case 'video': case 'audio': return media(data, tab);
      default: return nothing(data.reason, tab);
    }
  } catch (error) { return nothing(`Die Vorschau ist nicht möglich: ${error?.message || error}`, tab); }
}

function nothing(reason, tab) {
  return { nodes: [h('div.empty', h('h2', 'Keine Vorschau'), h('p', reason || 'Für diesen Dateityp gibt es keine Vorschau.'),
    tab.type === 'file' ? h('button.btn.main', { onclick: () => shell('open_file', { id: tab.id, reveal: false }) }, 'Im Standardprogramm öffnen') : h('button.btn.main', { onclick: () => shell('save_attachment', { id: tab.id, index: tab.index }) }, 'Anhang sichern …'))] };
}

// PDF ------------------------------------------------------------------------------------------

let pdfReady;
export function loadPdf() {
  return (pdfReady ||= (async () => {
    const lib = await import('../vendor/pdfjs/pdf.min.mjs');
    globalThis.pdfjsLib = lib;
    lib.GlobalWorkerOptions.workerSrc = new URL('../vendor/pdfjs/pdf.worker.min.mjs', import.meta.url).href;
    return { lib, ui: await import('../vendor/pdfjs/pdf_viewer.mjs') };
  })());
}

async function pdf(address, tab) {
  const { lib, ui } = await loadPdf();
  const base = new URL('../vendor/pdfjs/', import.meta.url).href;
  const bytes = await (await fetch(address)).arrayBuffer();
  const password = h('input', { type: 'password', placeholder: 'Kennwort' });
  const lockedText = h('p', 'Gib das Kennwort ein, um das PDF anzusehen. Es wird nicht gespeichert.');
  const locked = h('form.empty', { hidden: true }, h('h2', 'Dieses PDF ist geschützt'), lockedText, h('div.line', password, h('button.btn.main', { type: 'submit' }, 'Entsperren')));
  const task = lib.getDocument({ data: bytes, cMapUrl: `${base}cmaps/`, cMapPacked: true, standardFontDataUrl: `${base}standard_fonts/`, wasmUrl: `${base}wasm/`, iccUrl: `${base}iccs/`, isEvalSupported: false });
  const inner = h('div.pdfViewer'), scroll = h('div.pdfscroll', { tabIndex: 0 }, inner), area = h('div.pdfarea', scroll);
  const events = new ui.EventBus(), links = new ui.PDFLinkService({ eventBus: events }), finder = new ui.PDFFindController({ eventBus: events, linkService: links });
  let viewer, observer;
  const page = h('input.num', { type: 'text', value: '1', ariaLabel: 'Seite', style: { width: '44px', 'text-align': 'right' }, onchange: () => { viewer.currentPageNumber = Math.max(1, Math.min(viewer.pagesCount, Number(page.value) || 1)); } });
  const pages = h('span.num', ''), zoom = h('span.num', { style: { width: '44px', 'text-align': 'center' } });
  const found = h('span.num.soft'), query = h('input', { type: 'search', placeholder: 'Im PDF suchen', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); search(e.shiftKey, true); } if (e.key === 'Escape') { query.value = ''; search(); scroll.focus(); } } });
  const search = (back = false, again = false) => events.dispatch('find', { source: window, type: again ? 'again' : '', query: query.value, caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: back, matchDiacritics: false });
  query.oninput = debounce(() => search(), 200);
  const scale = (value) => { viewer.currentScaleValue = value; };
  const bar = h('div.viewbar', page, pages, h('span.grow'), tool('zoom-out', 'Verkleinern', () => viewer.decreaseScale()), zoom, tool('zoom-in', 'Vergrößern', () => viewer.increaseScale()), h('span.wide', tool('arrow-both', 'Seitenbreite', () => scale('page-width')), tool('screen-normal', 'Ganze Seite', () => scale('page-fit')),
    tool('refresh', 'Ansicht drehen', () => { viewer.pagesRotation = (viewer.pagesRotation + 90) % 360; })), tool('files', 'Seiten ordnen, drehen, trennen oder zusammenfügen …', async () => (await import('./pages.js')).editPages([{ id: tab.id, index: tab.index, name: tab.title }])), h('span.grow'), found, query, h('span.wide', tool('arrow-up', 'Voriger Treffer', () => search(true, true)), tool('arrow-down', 'Nächster Treffer', () => search(false, true))));
  events.on('pagechanging', (e) => { page.value = e.pageNumber; });
  events.on('scalechanging', (e) => { zoom.textContent = `${Math.round(e.scale * 100)} %`; });
  const matches = ({ matchesCount: m }) => { found.textContent = query.value ? (m?.total ? `${m.current} von ${number(m.total)}` : 'Keine Treffer') : ''; };
  events.on('updatefindmatchescount', matches); events.on('updatefindcontrolstate', matches);
  // Links im PDF führen nie von selbst ins Netz.
  scroll.addEventListener('click', (e) => { const a = e.target.closest?.('a[href]'); if (a && /^(https?|mailto):/.test(a.href)) { e.preventDefault(); shell('open_link', { url: a.href }); } }, true);
  task.onPassword = (retry, reason) => { locked.hidden = false; if (reason === 2) lockedText.textContent = 'Das Kennwort stimmt nicht.'; password.value = ''; password.focus(); locked.onsubmit = (e) => { e.preventDefault(); locked.hidden = true; retry(password.value); }; };
  return {
    nodes: [bar, locked, area],
    ready: async () => {
      viewer = new ui.PDFViewer({ container: scroll, viewer: inner, eventBus: events, linkService: links, findController: finder, annotationMode: 1 });
      links.setViewer(viewer);
      events.on('pagesinit', () => { scale('page-width'); if (viewer.currentScale > 1.4) viewer.currentScale = 1.4; });
      let doc;
      try { doc = await task.promise; } catch (error) { if (error?.name !== 'AbortException' && area.isConnected) area.replaceChildren(h('div.empty', h('h2', 'Das PDF ist beschädigt'), h('p', error.message))); return; }
      pages.textContent = ` von ${number(doc.numPages)}`;
      viewer.setDocument(doc); links.setDocument(doc);
      observer = new ResizeObserver(debounce(() => { if (['page-width', 'page-fit'].includes(viewer.currentScaleValue)) scale(viewer.currentScaleValue); else viewer.update(); }, 120));
      observer.observe(area);
    },
    find: () => { query.focus(); query.select(); },
    close: () => { observer?.disconnect(); viewer?.setDocument(null); task.destroy(); },
  };
}

// Dokumente in einem abgeschotteten Rahmen: keine Skripte, keine Netzinhalte ------------------

const PAPER = `html{background:#fff;color:#1b2322}body{font:15px/1.6 -apple-system,"SF Pro Text","Noto Sans",sans-serif;max-width:46em;margin:0 auto;padding:28px 32px;overflow-wrap:break-word}
img{max-width:100%;height:auto}table{border-collapse:collapse}td,th{border:1px solid #cdd6d4;padding:4px 8px;vertical-align:top}pre,code{font:12.5px/1.5 ui-monospace,Menlo,monospace;background:#f0f4f3}pre{padding:10px 12px;overflow:auto}blockquote{margin:0 0 1em;padding-left:14px;border-left:4px solid #cdd6d4;color:#4d5c5a}a{color:#2b6a57}`;
const MAILCSS = 'html{background:#fff;color:#1b2322}body{font:14px/1.5 -apple-system,"SF Pro Text","Noto Sans",sans-serif;margin:18px;overflow-wrap:break-word}img{max-width:100%}pre{white-space:pre-wrap;font:inherit}';

function frame(html, css = PAPER) {
  const node = h('iframe.paper', { title: 'Dokument' });
  node.setAttribute('sandbox', 'allow-same-origin'); // ohne allow-scripts
  node.srcdoc = `<!doctype html><meta charset="utf-8"><style>${css}</style>${html}`;
  node.onload = () => node.contentDocument?.addEventListener('click', (e) => {
    const a = e.target.closest?.('a');
    if (!a) return;
    const target = a.getAttribute('href') || '';
    if (target.startsWith('#')) return;
    e.preventDefault();
    if (/^(https?|mailto):/i.test(target)) shell('open_link', { url: target });
  });
  return node;
}
const finderFor = (node) => {
  const input = h('input', { type: 'search', placeholder: 'Suchen', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); node.contentWindow.find(input.value, false, e.shiftKey, true); input.focus(); } } });
  return { bar: h('div.viewbar', h('span.grow'), input), find: () => { input.focus(); input.select(); } };
};
function paper(html, notes = []) {
  const node = frame(html), { bar, find } = finderFor(node);
  bar.prepend(...notes);
  return { nodes: [bar, node], find };
}

async function word(address, tab) {
  const bytes = await (await fetch(address)).arrayBuffer();
  try {
    const result = await window.mammoth.convertToHtml({ arrayBuffer: bytes });
    return paper(result.value || '<p><em>Das Dokument enthält keinen Text.</em></p>', [h('span', 'Leseansicht, das Layout in Word kann abweichen')]);
  } catch { return nothing('Das Word-Dokument ist beschädigt oder geschützt.', tab); }
}

// E-Mail ---------------------------------------------------------------------------------------

function mail(data, tab) {
  const body = h('div.mailbody');
  const escape = (text) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;');
  let inner, turn = 0;
  const show = async (part, button) => {
    const mine = ++turn;
    inner?.close?.(); inner = null;
    for (const b of buttons) b.classList.toggle('on', b === button);
    if (!part) {
      const html = data.html ? data.html.replace(/\{\{anhang:(\d+)\}\}/g, (_, n) => url(`attachment/${tab.id}/${n}`)) : `<pre>${escape(data.text)}</pre>`;
      const node = frame(html, MAILCSS), blocked = /<img[^>]+src=["']?https?:/i.test(html);
      inner = { nodes: [blocked && h('div.viewbar', icon('shield'), h('span', 'Bilder aus dem Internet sind blockiert, damit der Absender nichts über dich erfährt.')), node].filter(Boolean) };
    } else {
      const target = { type: 'attachment', id: tab.id, index: part.index, title: part.name };
      const described = await api('preview', { id: tab.id, attachment: part.index });
      const made = await render(described, target);
      if (mine !== turn) return made.close?.();
      inner = made;
    }
    body.replaceChildren(...inner.nodes);
    inner.ready?.();
  };
  const parts = data.attachments.filter((a) => !a.inline);
  const text = h('button.part', { onclick: (e) => show(null, e.currentTarget) }, icon('mail'), 'Nachricht');
  const kindOf = (ext) => ({ pdf: 'pdf', eml: 'mail', docx: 'text', doc: 'text', xlsx: 'table', xls: 'table', csv: 'table', pptx: 'slides', zip: 'archive', jpg: 'image', jpeg: 'image', png: 'image', gif: 'image', heic: 'image' })[ext] || 'other';
  const files = parts.map((p) => h('button.part', { title: `${p.name}, ${size(p.size)}`, onclick: (e) => show(p, e.currentTarget),
    ondblclick: async () => (await import('./editor.js')).openTab({ type: 'attachment', id: tab.id, index: p.index, title: p.name, kind: kindOf(p.ext) }) }, typeIcon(kindOf(p.ext)), h('span.cut', p.name), h('small.soft', size(p.size))));
  const buttons = [text, ...files];
  const line = (name, value) => value && [h('dt', name), h('dd', value)];
  const head = h('div.mailhead', h('h2', data.subject), h('dl', line('Von', data.from), line('An', data.to), line('Kopie', data.cc), line('Datum', data.date && moment(data.date))), files.length ? h('div.parts', buttons) : null);
  // Besteht die Nachricht praktisch nur aus einem PDF, zeigt ein Klick es an. Start ist immer der Text.
  return { nodes: [head, body], ready: () => show(null, text), close: () => { turn++; inner?.close?.(); }, find: () => inner?.find?.() };
}

// Bilder, Medien ------------------------------------------------------------------------------

function picture(address, notice, tab) {
  const img = h('img.fit', { alt: '', draggable: false }), area = h('div.picture', img);
  let scale = 0, turn = 0;
  const label = h('span.num', 'Eingepasst');
  const apply = () => {
    img.className = scale ? '' : 'fit';
    img.style.width = scale ? `${img.naturalWidth * scale}px` : '';
    img.style.transform = turn ? `rotate(${turn}deg)` : '';
    label.textContent = scale ? `${Math.round(scale * 100)} %` : 'Eingepasst';
  };
  const zoom = (factor) => { scale = Math.max(0.05, Math.min(12, (scale || img.clientWidth / (img.naturalWidth || 1)) * factor)); apply(); };
  img.ondblclick = () => { scale = scale ? 0 : 1; apply(); };
  area.onwheel = (e) => { if (e.ctrlKey || e.metaKey) { e.preventDefault(); zoom(e.deltaY < 0 ? 1.12 : 0.89); } };
  const info = h('span');
  img.onload = () => { info.textContent = notice || `${number(img.naturalWidth)} × ${number(img.naturalHeight)} Pixel`; };
  img.onerror = () => area.replaceChildren(...nothing(tab ? 'macOS kann für diese Datei kein Vorschaubild erzeugen.' : 'Das Bild ist beschädigt oder hat ein unbekanntes Format.', tab || { type: 'file' }).nodes);
  img.src = address;
  return { nodes: [h('div.viewbar', info, h('span.grow'), tool('zoom-out', 'Verkleinern', () => zoom(0.8)), label, tool('zoom-in', 'Vergrößern', () => zoom(1.25)), tool('screen-normal', 'Einpassen', () => { scale = 0; apply(); }), tool('refresh', 'Ansicht drehen', () => { turn = (turn + 90) % 360; apply(); })), area] };
}

function media(data, tab) {
  const node = h(data.type, { controls: true, preload: 'metadata', src: url(data.url) });
  const area = h('div.media', node);
  node.onerror = () => area.replaceChildren(...nothing('Dieses Format kann hier nicht abgespielt werden.', tab).nodes);
  return { nodes: [area], close: () => { node.pause(); node.removeAttribute('src'); node.load(); } };
}

// Text und Code --------------------------------------------------------------------------------

function source({ text, lang, cut }) {
  const pre = h('pre'), prose = !lang;
  const known = lang && window.hljs?.getLanguage(lang);
  // highlight.js maskiert den Quelltext und erzeugt nur eigene span-Elemente.
  if (known && text.length < 300000) pre.innerHTML = window.hljs.highlight(text, { language: lang }).value; else pre.textContent = text;
  const lines = !prose && h('pre.lines', Array.from({ length: text.split('\n').length }, (_, i) => i + 1).join('\n'));
  const area = h('div.source' + (prose ? '.prose' : ''), { tabIndex: 0 }, lines, pre);
  const input = h('input', { type: 'search', placeholder: 'Suchen', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); search(e.shiftKey ? -1 : 1); } } }), info = h('span.num');
  let at = -1, last = '';
  const search = (step) => {
    const word = input.value.toLowerCase();
    CSS.highlights?.delete('found');
    if (!word) { info.textContent = ''; return; }
    if (word !== last) { at = -1; last = word; }
    const walker = document.createTreeWalker(pre, NodeFilter.SHOW_TEXT), ranges = [];
    for (let n = walker.nextNode(); n && ranges.length < 5000; n = walker.nextNode()) {
      const hay = n.data.toLowerCase();
      for (let i = hay.indexOf(word); i >= 0; i = hay.indexOf(word, i + word.length)) { const r = new Range(); r.setStart(n, i); r.setEnd(n, i + word.length); ranges.push(r); }
    }
    if (!ranges.length) { info.textContent = 'Keine Treffer'; return; }
    at = (at + step + ranges.length) % ranges.length;
    info.textContent = `${at + 1} von ${number(ranges.length)}`;
    const selection = getSelection(); selection.removeAllRanges(); selection.addRange(ranges[at]);
    const box = ranges[at].getBoundingClientRect(), view = area.getBoundingClientRect();
    if (box.top < view.top + 20 || box.bottom > view.bottom - 20) area.scrollTop += box.top - view.top - view.height / 3;
  };
  return { nodes: [h('div.viewbar', cut && h('span', 'Gezeigt wird der Anfang der Datei.'), h('span.grow'), info, input), area], find: () => { input.focus(); input.select(); } };
}

function table(sheets) {
  const area = h('div.sheet', { tabIndex: 0 }), tabs = h('div.sheettabs'), info = h('span');
  const letters = (n) => { let s = ''; for (n++; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };
  const show = (i) => {
    const sheet = sheets[i], width = Math.max(0, ...sheet.rows.map((r) => r.length));
    [...tabs.children].forEach((b, n) => b.classList.toggle('on', n === i));
    info.textContent = sheet.total > sheet.rows.length ? `Die ersten ${number(sheet.rows.length)} von ${number(sheet.total)} Zeilen` : `${number(sheet.total)} Zeilen`;
    area.replaceChildren(sheet.rows.length ? h('table', h('thead', h('tr', h('th'), Array.from({ length: width }, (_, n) => h('th', letters(n))))),
      h('tbody', sheet.rows.map((r, n) => h('tr', h('th', n + 1), Array.from({ length: width }, (_, c) => h('td' + (/^-?[\d.]+(,\d+)?\s?[€%]?$/.test(r[c] || '') ? '.r' : ''), { title: (r[c] || '').length > 40 ? r[c] : '' }, r[c] || '')))))) : h('div.empty', 'Dieses Blatt ist leer.'));
  };
  tabs.append(...sheets.map((s, i) => h('button', { onclick: () => show(i) }, s.name || 'Tabelle')));
  if (!sheets.length) return { nodes: [h('div.empty', 'Die Tabelle enthält keine Blätter.')] };
  show(0);
  return { nodes: [h('div.viewbar', info), area, sheets.length > 1 && tabs].filter(Boolean) };
}

function slides(data, tab) {
  const first = data.image && tab.type === 'file' && h('img', { alt: 'Erste Folie', src: url(`thumb/${tab.id}/1600`), onerror: (e) => e.target.remove() });
  return { nodes: [h('div.viewbar', 'Textansicht der Folien. Das volle Layout zeigt das Standardprogramm.'), h('div.scroll', h('div.slides', first, data.slides.map((text) => h('section', text || '(Folie ohne Text)'))))] };
}

function archive(entries) {
  return { nodes: [h('div.viewbar', `${number(entries.length)} Einträge im Archiv`), h('div.scroll', h('div.lines-list', entries.map((e) => h('div', icon(e.name.endsWith('/') ? 'folder' : 'file'), h('span.grow.cut', e.name), h('span.soft.num', e.name.endsWith('/') ? '' : size(e.size))))))] };
}
