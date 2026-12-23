// PDF-Seiten ordnen, drehen, trennen und zusammenfügen. Gesichert wird immer eine neue Datei.
import { h, icon, plural, quickPick, toast, tool } from './dom.js';
import { api, S, shell, url } from './store.js';
import { openTab } from './editor.js';
import { loadPdf } from './viewers.js';

const stem = (name) => name.replace(/\.pdf$/i, '');

/** docs: [{id, index?, name}] */
export async function editPages(docs) {
  const before = document.activeElement;
  const sources = []; // {id, index, name, doc}
  let pages = [], dragged = null;
  const grid = h('div.pages', { tabIndex: -1 }), sum = h('span.soft.grow'), note = h('p.pagenote', { hidden: true });
  const name = h('input', { type: 'text', ariaLabel: 'Name der neuen Datei', placeholder: 'Name der neuen Datei' });
  const go = h('button.btn.main', { type: 'button', onclick: save }, 'Als neues PDF sichern …');
  const each = h('button.btn', { type: 'button', onclick: () => { const all = pages.slice(1).every((p) => p.cut); pages.forEach((p, i) => { p.cut = i > 0 && !all; }); draw(); } }, 'Jede Seite einzeln');
  const veil = h('div.veil', h('div.dialog.wide.pagesdialog', { role: 'dialog', ariaLabel: 'PDF-Seiten bearbeiten' }, h('h2', 'PDF-Seiten bearbeiten'),
    h('p', 'Ziehe Seiten in die gewünschte Reihenfolge, drehe oder entferne sie. Es entsteht immer eine neue Datei, die Originale bleiben unverändert.'),
    h('div.btnrow.pagetools', h('button.btn', { type: 'button', onclick: addMore }, icon('add'), 'PDF hinzufügen …'), h('button.btn', { type: 'button', onclick: () => { pages.forEach((p) => { p.turn = (p.turn + 90) % 360; }); draw(); } }, icon('refresh'), 'Alle drehen'), each,
      h('button.btn', { type: 'button', onclick: () => { pages = sources.flatMap(fresh); draw(); } }, 'Zurücksetzen')),
    grid, note, h('div.actions', name, sum, h('button.btn', { type: 'button', onclick: close }, 'Abbrechen'), go)));
  const seen = new IntersectionObserver((entries) => { for (const e of entries) if (e.isIntersecting) { seen.unobserve(e.target); e.target.render?.(); } }, { root: grid, rootMargin: '300px' });

  function close() { seen.disconnect(); for (const s of sources) s.task?.destroy(); veil.remove(); before?.focus?.({ preventScroll: true }); }
  veil.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); };
  const fresh = (s, source) => Array.from({ length: s.count }, (_, i) => ({ source, page: i + 1, turn: 0, cut: false }));

  async function add(list) {
    const known = list.filter((d) => !sources.some((s) => s.id === d.id && s.index === (d.index ?? null)));
    const infos = await api('pdf_info', { sources: known.map((d) => ({ id: d.id, index: d.index ?? null })) });
    const { lib } = await loadPdf(), base = new URL('../vendor/pdfjs/', import.meta.url).href;
    known.forEach((d, i) => {
      const info = infos[i];
      if (info.error) return toast(`${d.name}: ${info.error}`, { bad: true });
      const index = d.index ?? null, task = lib.getDocument({ url: url(index === null ? `file/${d.id}` : `attachment/${d.id}/${index}`), disableRange: true, disableStream: true, cMapUrl: `${base}cmaps/`, cMapPacked: true, standardFontDataUrl: `${base}standard_fonts/`, wasmUrl: `${base}wasm/`, isEvalSupported: false });
      task.promise.catch(() => {});
      sources.push({ id: d.id, index, name: d.name, count: info.pages, signed: info.signed, task });
      pages.push(...fresh({ count: info.pages }, sources.length - 1));
    });
    const signed = sources.filter((s) => s.signed);
    note.hidden = !signed.length;
    note.textContent = signed.length ? `„${signed[0].name}“ trägt eine digitale Unterschrift. Sie gilt nur für das Original, nicht für die neue Datei.` : '';
    if (!name.value && sources.length) name.value = `${stem(sources[0].name)} ${sources.length > 1 ? 'zusammengefügt' : 'bearbeitet'}`;
    draw();
  }
  function addMore() { quickPick({ placeholder: 'PDF suchen', items: async (text) => {
    const rows = await api('lookup', { query: { scope: 'all', kinds: ['pdf'], text, sort: 'modified', desc: true }, limit: 40 });
    return rows.filter((r) => !r.missing && !sources.some((s) => s.id === r.id && s.index === null)).map((r) => ({ text: r.name, detail: r.dir, kind: 'pdf', run: () => add([r]) }));
  } }); }

  function move(from, to) {
    if (from === to || to < 0 || to >= pages.length) return;
    // Trennstellen gehören zur Position, nicht zur Seite.
    const cuts = pages.map((p) => p.cut);
    pages.splice(to, 0, ...pages.splice(from, 1));
    pages.forEach((p, i) => { p.cut = cuts[i]; });
    draw(to);
  }
  const remove = (i) => { const [gone] = pages.splice(i, 1); if (gone.cut && pages[i]) pages[i].cut = i > 0; draw(Math.min(i, pages.length - 1)); };

  async function render(p, box) {
    try {
      const doc = await sources[p.source].task.promise, page = await doc.getPage(p.page);
      const rotation = (page.rotate + p.turn) % 360, plain = page.getViewport({ scale: 1, rotation });
      const scale = Math.min(118 / plain.width, 150 / plain.height), dpr = Math.min(2, devicePixelRatio || 1), view = page.getViewport({ scale: scale * dpr, rotation });
      const canvas = h('canvas', { width: Math.ceil(view.width), height: Math.ceil(view.height), style: { width: `${view.width / dpr}px` } });
      await page.render({ canvas, canvasContext: canvas.getContext('2d'), viewport: view }).promise;
      p.image = canvas; p.imageTurn = p.turn;
      if (box.isConnected) box.replaceChildren(canvas);
    } catch { if (box.isConnected) box.replaceChildren(h('span.faint', 'Keine Vorschau')); }
  }

  function draw(focus) {
    const top = grid.scrollTop;
    let part = 1;
    grid.replaceChildren(...pages.map((p, i) => {
      if (p.cut && i > 0) part++;
      const box = h('div.sheetbox', p.image && p.imageTurn === p.turn ? p.image : h('span.faint', String(p.page)));
      if (!(p.image && p.imageTurn === p.turn)) { box.render = () => render(p, box); seen.observe(box); }
      const label = sources.length > 1 ? `${sources[p.source].name}, Seite ${p.page}` : `Seite ${p.page}`;
      const node = h('div.page' + (p.cut && i > 0 ? '.split' : ''), { tabIndex: 0, draggable: true, title: label, ariaLabel: label,
        ondragstart: (e) => { dragged = i; e.dataTransfer.setData('application/x-doczilla-page', String(i)); e.dataTransfer.effectAllowed = 'move'; }, ondragend: () => { dragged = null; },
        ondragover: (e) => { if (dragged !== null) { e.preventDefault(); node.classList.add('drop'); } }, ondragleave: () => node.classList.remove('drop'), ondrop: (e) => { e.preventDefault(); if (dragged !== null) move(dragged, i); },
        onkeydown: (e) => {
          if (e.target !== node) return;
          const run = { ArrowLeft: () => (e.altKey ? move(i, i - 1) : node.previousElementSibling?.focus()), ArrowRight: () => (e.altKey ? move(i, i + 1) : node.nextElementSibling?.focus()), Delete: () => remove(i), Backspace: () => remove(i), r: () => { p.turn = (p.turn + 90) % 360; draw(i); } }[e.key];
          if (run) { e.preventDefault(); run(); }
        } }, p.cut && i > 0 && h('span.partmark', `Teil ${part}`), box, h('div.pagebar', h('span.cut.soft.grow', sources.length > 1 ? `${p.source + 1} / ${p.page}` : String(p.page)),
        i > 0 && tool('split-horizontal', p.cut ? 'Nicht mehr trennen' : 'Vor dieser Seite trennen', () => { p.cut = !p.cut; draw(i); }, p.cut), tool('refresh', 'Nach rechts drehen', () => { p.turn = (p.turn + 90) % 360; draw(i); }), tool('close', 'Seite weglassen', () => remove(i))));
      return node;
    }));
    grid.scrollTop = top;
    if (focus >= 0) grid.children[focus]?.focus({ preventScroll: true });
    const count = pages.length ? part : 0;
    each.textContent = pages.length > 1 && pages.slice(1).every((p) => p.cut) ? 'Nicht trennen' : 'Jede Seite einzeln';
    each.disabled = pages.length < 2;
    go.disabled = !pages.length;
    go.textContent = count > 1 ? `${count} neue PDFs sichern …` : 'Als neues PDF sichern …';
    sum.textContent = plural(pages.length, 'Seite', 'Seiten') + (sources.length > 1 ? ` aus ${sources.length} PDFs` : '');
  }

  async function save() {
    const parts = [];
    pages.forEach((p, i) => { if (!i || p.cut) parts.push([]); parts.at(-1).push({ source: p.source, page: p.page, turn: p.turn }); });
    go.disabled = true;
    try {
      const done = await shell('pdf_save', { sources: sources.map(({ id, index }) => ({ id, index })), parts, name: name.value.trim() || 'Neues PDF' });
      if (!done) return;
      close();
      toast(done.paths.length > 1 ? `${done.paths.length} neue PDFs gesichert.` : `Gesichert: ${done.paths[0]}`);
      if (done.ids.length) { const item = await api('item', { id: done.ids[0] }); openTab({ type: 'file', id: item.id, title: item.name, kind: item.kind, category: item.category }); }
    } catch { /* Die Meldung steht schon da, der Dialog bleibt offen. */ } finally { go.disabled = !pages.length; }
  }

  document.body.append(veil);
  draw();
  await add(docs).catch(() => {});
  if (!sources.length) close(); else grid.children[0]?.focus({ preventScroll: true });
}

/** PDFs aus der Auswahl, sonst eines suchen */
export function startPages(rows) {
  const docs = rows.filter((r) => r.kind === 'pdf' && !r.missing);
  if (docs.length) return editPages(docs);
  quickPick({ placeholder: 'Welches PDF bearbeiten?', items: async (text) => (await api('lookup', { query: { scope: 'all', kinds: ['pdf'], text, sort: 'modified', desc: true }, limit: 40 })).filter((r) => !r.missing).map((r) => ({ text: r.name, detail: r.dir, kind: 'pdf', run: () => editPages([r]) })) });
}
