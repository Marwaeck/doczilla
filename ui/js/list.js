import { $, color, day, dueText, h, icon, isoDay, KINDS, menu, money, number, plural, quickPick, size, tool, typeIcon } from './dom.js';
import { api, byId, categoryColor, fire, layout, on, S, saveLayout, shell, url } from './store.js';
import * as act from './actions.js';
import { openTab } from './editor.js';
import { fileAway } from './filing.js';
import { filterDay, filterSender, linkAll, pickSender, rangeText, showValue } from './facts.js';
import { startPages } from './pages.js';
import { fill } from './glimpse.js';
import { reviewSuggestions } from './suggest.js';
import { taxExport } from './tax.js';
import { hideExt, openTypes } from './types.js';

const PAGE = 100;
let rows = new Map(); // Position -> Zeile
let wanted = new Set();
let sums = {};
let total = 0, bytes = 0, turn = 0, cursor = -1, anchor = -1;
let box, canvas;

export const selectedRows = () => [...rows.values()].filter((r) => S.selection.has(r.id));
const deep = () => S.query.text.trim().length > 0;
const heightOf = () => (deep() ? 48 : 28);

export function title() {
  const q = S.query, names = { all: 'Alle Dateien', recent: 'Zuletzt geändert', favorites: 'Favoriten', due: 'Fristen', invoices: 'Rechnungen', filing: 'Vorschläge zur Ablage', unsorted: 'Nicht zugeordnet', mail: 'Apple Mail', missing: 'Fehlende Dateien', duplicates: 'Dubletten' };
  if (names[q.scope]) return names[q.scope];
  if (q.scope === 'folder') return act.folderPath(byId('folders', q.id)).join(' / ') || 'Ordner';
  return byId({ category: 'categories', tag: 'tags', source: 'sources', rule: 'rules' }[q.scope], q.id)?.name || 'Dateien';
}

/** Fragt den Kern ab. keep: Scrollposition und Auswahl behalten (nach Änderungen im Hintergrund). */
export async function load(keep = false) {
  const mine = ++turn;
  const result = await api('query', { query: S.query, limit: PAGE });
  if (mine !== turn) return;
  const first = keep && box ? Math.floor(box.scrollTop / heightOf()) : 0;
  rows = new Map(result.rows.map((r, i) => [i, r]));
  wanted = new Set([0]);
  ({ total, bytes, sums } = result);
  if (!keep) { cursor = anchor = -1; }
  drawHead();
  if (!keep && box) box.scrollTop = 0;
  if (first) await need(first, first + 60);
  paint();
  fire('selection');
}

async function need(from, to) {
  const mine = turn, jobs = [];
  for (let page = Math.floor(from / PAGE); page * PAGE < Math.min(to, total); page++) {
    if (page < 0 || wanted.has(page)) continue;
    wanted.add(page);
    jobs.push(api('rows', { offset: page * PAGE, limit: PAGE }).then((list) => { if (mine === turn) list.forEach((r, i) => rows.set(page * PAGE + i, r)); }));
  }
  if (jobs.length) { await Promise.all(jobs); return true; }
}

const bills = () => S.query.scope === 'invoices';
const BILL_COLS = [['name', 'Name', ''], ['sender', 'Absender', 'c-cat'], ['category', 'Kategorie', 'c-tags'], ['amount', 'Betrag', 'c-date.sum'], ['billed', 'Datum', 'c-size']];
/** Die Datumsspalte zeigt, wonach gerade sortiert oder gefiltert wird. */
function dated() {
  const q = S.query, field = q.sort.startsWith('field:') && byId('fields', Number(q.sort.slice(6)));
  if (field) return { key: q.sort, text: field.name, show: (r) => (field.id in r.fields ? showValue(field, r.fields[field.id]) : '') };
  if (q.scope === 'due') return { key: 'due', text: 'Frist', show: (r) => isoDay(r.due) };
  if (q.sort === 'day' || q.day_from || q.day_to) return { key: 'day', text: 'Datum', show: (r) => isoDay(r.day) };
  return { key: 'modified', text: 'Geändert', show: (r) => day(r.modified) };
}
const cols = () => { const d = dated(); return [['name', 'Name', ''], ['sender', 'Absender', 'c-from'], ['category', 'Kategorie', 'c-cat'], [null, 'Tags', 'c-tags'], [d.key, d.text, 'c-date'], ['size', 'Größe', 'c-size']]; };

export function drawHead() {
  const q = S.query, active = q.kinds.length || q.categories.length || q.tags.length || q.days || q.senders.length || q.day_from || q.day_to;
  const filter = (text, isOn, run, clear) => h('button.filter' + (isOn ? '.on' : ''), { onclick: run }, text, isOn ? h('span', { title: 'Filter entfernen', onclick: (e) => { e.stopPropagation(); clear(); act.setScope(q.scope, q.id); } }, icon('close')) : icon('chevron-down'));
  const toggle = (list, value) => { const at = q[list].indexOf(value); if (at < 0) q[list].push(value); else q[list].splice(at, 1); act.setScope(q.scope, q.id); };
  const pick = (placeholder, list, items) => quickPick({ placeholder, multi: true, items: items.map((i) => ({ ...i, on: q[list].includes(i.value), run: i.run || (() => toggle(list, i.value)) })) });
  const names = (list, source) => q[list].map((id) => byId(source, id)?.name).filter(Boolean).join(', ');
  const head = [h('div.listhead', h('h1.cut', title()), h('span.count.num', number(total)), h('span.grow'),
    q.scope === 'unsorted' && total ? h('button.btn.slim', { onclick: reviewSuggestions }, 'Vorschläge') : null,
    bills() && total ? h('button.btn.slim', { onclick: taxExport }, 'Steuerjahr auswerten …') : null,
    q.scope === 'filing' && total ? h('button.btn.slim', { onclick: async () => fileAway((await api('lookup', { query: q, limit: 200 }))) }, 'Alle ablegen …') : null,
    q.scope === 'duplicates' ? null : tool(q.desc ? 'arrow-down' : 'arrow-up', 'Reihenfolge umkehren', () => { q.desc = !q.desc; fire('query'); }),
    tool('list-ordered', 'Sortieren nach …', (e) => menu(e, [['name', 'Name'], ['modified', 'Geändert'], ['created', 'Erstellt'], ['size', 'Größe'], ['kind', 'Art'], ['category', 'Kategorie'], ['path', 'Speicherort'], ['due', 'Frist'], ['day', 'Dokumentdatum'], ['sender', 'Absender'], ['billed', 'Rechnungsdatum'], ['amount', 'Rechnungsbetrag'], ...S.data.fields.map((f) => [`field:${f.id}`, f.name])].map(([key, text]) => ({ icon: q.sort === key ? 'check' : 'blank', text, run: () => { q.sort = key; fire('query'); } })))),
    tool(layout.gallery ? 'list-flat' : 'layout', layout.gallery ? 'Als Liste zeigen' : 'Als Galerie zeigen', () => { layout.gallery = !layout.gallery; saveLayout(); drawHead(); paint(); }),
    q.text || active ? tool('save', 'Suche speichern', act.saveSearch) : null),
  h('div.filters',
    filter(q.senders.length > 1 ? `${q.senders.length} Absender` : q.senders[0] || 'Absender', q.senders.length, filterSender, () => { q.senders = []; }),
    filter(q.day_from || q.day_to ? rangeText(q.day_from, q.day_to) : 'Jahr', q.day_from || q.day_to, filterDay, () => { q.day_from = q.day_to = null; }),
    filter(q.kinds.length ? q.kinds.map(act.kindName).join(', ') : 'Art', q.kinds.length, () => pick('Nach Art filtern', 'kinds', [...Object.entries(KINDS).filter(([k]) => S.data.kinds[k]).map(([value, [text]]) => ({ value, text, kind: value, detail: number(S.data.kinds[value]) })), { text: 'Dateitypen abwählen …', icon: 'settings-gear', run: openTypes }]), () => { q.kinds = []; }),
    filter(names('categories', 'categories') || 'Kategorie', q.categories.length, () => pick('Nach Kategorie filtern', 'categories', S.data.categories.map((c) => ({ value: c.id, text: c.name, color: c.color, rider: true }))), () => { q.categories = []; }),
    filter(names('tags', 'tags') || 'Tags', q.tags.length, () => pick('Dateien müssen alle gewählten Tags haben', 'tags', S.data.tags.map((t) => ({ value: t.id, text: t.name, color: t.color }))), () => { q.tags = []; }),
    filter({ 7: 'Letzte 7 Tage', 30: 'Letzte 30 Tage', 365: 'Letztes Jahr' }[q.days] || 'Geändert', q.days, (e) => menu(e, [[null, 'Jederzeit'], [7, 'Letzte 7 Tage'], [30, 'Letzte 30 Tage'], [365, 'Letztes Jahr']].map(([days, text]) => ({ icon: q.days === days ? 'check' : 'blank', text, run: () => { q.days = days; act.setScope(q.scope, q.id); } }))), () => { q.days = null; })),
  layout.gallery ? null : h('div.cols' + (bills() ? '' : '.plainrow'), h('span'), (bills() ? BILL_COLS : cols()).map(([key, text, cls]) => h('button' + (cls ? `.${cls}` : ''), { onclick: () => { if (!key) return; if (q.sort === key) q.desc = !q.desc; else Object.assign(q, { sort: key, desc: ['modified', 'size', 'amount', 'billed', 'day'].includes(key) }); fire('query'); } }, text, q.sort === key && icon(q.desc ? 'chevron-down' : 'chevron-up'))))];
  if (!box) {
    canvas = h('div.canvas');
    box = h('div.rows', { tabIndex: 0, role: 'listbox', ariaLabel: 'Dateien', ariaMultiSelectable: 'true', onscroll: () => requestAnimationFrame(paint), onkeydown: keys }, canvas);
    new ResizeObserver(() => paint()).observe(box);
    // Klick in die leere Fläche hebt die Auswahl auf.
    box.onclick = (e) => { if (e.target === box || e.target === canvas) { S.selection.clear(); paint(); fire('selection'); } };
  }
  const list = $('#list');
  const bulk = list.querySelector('.bulk') || h('div.bulk', { hidden: true });
  const old = [...list.children].filter((c) => c !== box && c !== bulk);
  old.forEach((c) => c.remove());
  if (!box.isConnected) list.append(box, bulk);
  list.prepend(...head.filter(Boolean));
}

const marked = (text) => text.split(/(\u0001.*?\u0002)/).map((part) => (part.startsWith('\u0001') ? h('mark', part.slice(1, -1)) : part));
const flags = (r) => h('span.flags', r.favorite && icon('star-full'), r.has_note && icon('note'), r.attachment_count ? icon('attach') : null, r.links ? h('span', { title: plural(r.links, 'Verknüpfung', 'Verknüpfungen') }, icon('link')) : null, r.due && !r.due_done && h('span', { title: dueText(r.due) }, icon('calendar')), r.cloud && h('span', { title: 'Liegt nur in iCloud' }, icon('cloud')));
const state = (r, i) => (S.selection.has(r.id) ? ' sel' : '') + (i === cursor ? ' cur' : '') + (r.missing ? ' gone' : '');
const events = (r, i) => ({ role: 'option', ariaSelected: String(S.selection.has(r.id)), draggable: true, onclick: (e) => select(i, e), ondblclick: () => open(r, false), oncontextmenu: (e) => context(e, i),
  ondragstart: (e) => {
    if (!S.selection.has(r.id)) { S.selection = new Set([r.id]); paint(); }
    // Eigener Datentyp statt Dateiverweis: Der Finder kann das Original so nie bewegen.
    e.dataTransfer.setData('application/x-doczilla', JSON.stringify([...S.selection]));
    e.dataTransfer.effectAllowed = 'copy';
  } });

function row(r, i) {
  const c = byId('categories', r.category), tall = deep();
  return h('div.row' + (tall ? '.deep' : '') + (bills() ? '' : '.plainrow'), { ...events(r, i), title: r.mailbox ? r.name : r.path, style: { top: `${i * heightOf()}px`, ...color(c?.color) } }, h('i.spine'),
    h('div', h('div.name', { style: { padding: 0 } }, typeIcon(r.kind), h('span.cut', r.name), flags(r)), tall && h('div.snip.cut', r.snippet ? marked(r.snippet) : r.mailbox ? 'Apple Mail' : r.dir)),
    ...(bills() ? billCells(r, c) : [h('div.c-from', h('span.cut.soft', r.sender || '')), h('div.c-cat', h('span.cut.soft', c?.name || '')), h('div.c-tags', h('span.chips', r.tags.map((id) => byId('tags', id)).filter(Boolean).map((t) => h('span.chip', { style: color(t.color) }, h('i.dot'), t.name)))),
    h('div.c-date.soft.num', h('span.cut', dated().show(r))), h('div.c-size.soft.num', size(r.size))]));
}
const billCells = (r, c) => [h('div.c-cat', h('span.cut', r.invoice?.sender || '')), h('div.c-tags', h('span.cut.soft', c?.name || '')), h('div.c-date.sum.num', r.invoice?.cents == null ? h('span.faint', 'kein Betrag') : money(r.invoice.cents, r.invoice.currency)), h('div.c-size.soft.num', isoDay(r.invoice?.date))];

function card(r, i, x, y, w, high) {
  const c = byId('categories', r.category);
  const pic = h('div.pic');
  fill(pic, r);
  return h('div.card', { ...events(r, i), title: r.name, style: { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${high}px`, ...color(c?.color) } }, pic, h('div.cap.cut', r.name));
}

let drawn = new Map();
export async function paint() {
  if (!box) return;
  $('#work').classList.toggle('gallery', layout.gallery);
  if (!total) { drawn.clear(); canvas.style.height = 'auto'; canvas.replaceChildren(empty()); return drawBulk(); }
  const width = box.clientWidth, view = box.clientHeight;
  let from, to, place;
  if (layout.gallery) {
    const cols = Math.max(1, Math.floor((width - 16) / 160)), w = (width - 16) / cols, high = 176;
    canvas.style.height = `${Math.ceil(total / cols) * high + 16}px`;
    from = Math.max(0, Math.floor(box.scrollTop / high) - 1) * cols;
    to = Math.min(total, (Math.ceil((box.scrollTop + view) / high) + 1) * cols);
    place = (r, i) => card(r, i, 8 + (i % cols) * w, 8 + Math.floor(i / cols) * high, w, high);
    paint.cols = cols;
  } else {
    const high = heightOf();
    canvas.style.height = `${total * high}px`;
    from = Math.max(0, Math.floor(box.scrollTop / high) - 8);
    to = Math.min(total, Math.ceil((box.scrollTop + view) / high) + 8);
    place = row;
    paint.cols = 1;
  }
  const next = new Map();
  for (let i = from; i < to; i++) {
    const r = rows.get(i);
    if (!r) continue;
    // Unveränderte Zeilen bleiben stehen, damit Vorschaubilder nicht flackern.
    const key = JSON.stringify([r, bills(), dated().key, layout.gallery, width, deep(), S.dataTurn]), old = drawn.get(i);
    const node = old?.key === key ? old.node : place(r, i);
    node.className = node.className.replace(/ (sel|cur|gone)\b/g, '') + state(r, i);
    next.set(i, { key, node });
  }
  const nodes = [...next.values()].map((e) => e.node);
  if (nodes.length !== canvas.children.length || nodes.some((n, i) => canvas.children[i] !== n)) canvas.replaceChildren(...nodes);
  drawn = next;
  drawBulk();
  if (await need(from, to)) paint();
}

function empty() {
  const q = S.query, none = !S.data?.sources.length;
  if (none) {
    const names = ['Dokumente', 'Schreibtisch', 'Downloads'], checks = names.map((name, i) => h('label.line', h('input', { type: 'checkbox', checked: i === 0, value: name }), name));
    return h('div.empty', h('h2', 'Welche Ordner soll DocZilla zeigen?'), h('p', 'Deine Dateien bleiben genau dort, wo sie sind. DocZilla liest sie nur und merkt sich Tags, Kategorien und Ordner in einer eigenen Datenbank.'), checks,
      h('div', { style: { display: 'flex', gap: '8px', 'margin-top': '16px' } }, h('button.btn.main', { onclick: async (e) => {
        const chosen = checks.map((c) => c.firstChild).filter((c) => c.checked).map((c) => c.value);
        if (!chosen.length) return;
        e.currentTarget.disabled = true; e.currentTarget.textContent = 'Wird eingelesen …';
        try { await shell('add_suggested', { names: chosen }); } catch { drawn.clear(); paint(); }
      } }, 'Auswahl hinzufügen'), h('button.btn', { onclick: act.addSource }, 'Anderen Ordner wählen …')));
  }
  if (q.text || q.kinds.length || q.categories.length || q.tags.length || q.days) return h('div.empty', h('h2', 'Keine passenden Dateien'), h('p', 'Prüfe die Schreibweise oder nimm Filter heraus. Gesucht wird in Namen, Inhalten, Tags, Notizen und E-Mail-Anhängen.'),
    h('button.btn', { onclick: () => { Object.assign(q, { text: '', kinds: [], categories: [], tags: [], days: null }); $('#search').value = ''; act.setScope(q.scope, q.id); } }, 'Suche und Filter zurücksetzen'));
  const texts = { folder: ['Dieser Ordner ist leer', 'Ziehe Dateien aus einer anderen Liste hierher oder lass eine Regel ihn füllen.'], tag: ['Noch keine Datei mit diesem Tag', 'Ziehe Dateien auf den Tag in der Seitenleiste.'], category: ['Noch keine Datei in dieser Kategorie', 'Ziehe Dateien auf die Kategorie in der Seitenleiste.'],
    favorites: ['Noch keine Favoriten', 'Markiere Dateien mit der Taste F.'], due: ['Keine offenen Fristen', 'Eine Frist setzt du rechts unter Eigenschaften.'], mail: ['Noch keine E-Mails mit Anhang', S.data.status.index_left ? 'Das Postfach wird gerade gelesen.' : 'Sobald Apple Mail Nachrichten mit Anhang lädt, erscheinen sie hier.'], unsorted: ['Alles zugeordnet', 'Jede Datei hat eine Kategorie, einen Tag oder einen Ordner.'], duplicates: ['Keine Dubletten', 'Es gibt keine Dateien mit gleichem Inhalt.'] };
  const [head, text] = texts[q.scope] || ['Keine Dateien', S.data.status.scanning ? 'Die Speicherorte werden gerade eingelesen.' : 'Hier liegt nichts, was DocZilla anzeigen kann.'];
  return h('div.empty', h('h2', head), h('p', text));
}

function drawBulk() {
  const bar = $('#list .bulk');
  if (!bar) return;
  const n = S.selection.size;
  bar.hidden = n < 2;
  if (n < 2) return;
  const many = async (work) => work(await fullRows());
  bar.replaceChildren(h('span.num', `${number(n)} ausgewählt`), h('span.grow'), h('button.btn', { onclick: () => many(act.pickTags) }, 'Tags'), h('button.btn', { onclick: () => many(act.pickCategory) }, 'Kategorie'), h('button.btn', { onclick: () => many(act.pickFolders) }, 'Ordner'), h('button.btn', { onclick: () => many(linkAll) }, 'Verknüpfen'), allPdf() && h('button.btn', { onclick: () => many(startPages) }, 'Zusammenfügen …'), S.data.archive && h('button.btn', { onclick: () => many(fileAway) }, 'Ablegen …'), h('button.btn', { onclick: () => many(act.toggleFavorite) }, icon('star-empty')));
}

const allPdf = () => { const rows = selectedRows(); return rows.length === S.selection.size && rows.every((r) => r.kind === 'pdf'); };

/** Zeilen der Auswahl, auch wenn sie noch nicht geladen sind. */
export async function fullRows() {
  const known = new Map([...rows.values()].map((r) => [r.id, r]));
  return [...S.selection].map((id) => known.get(id) || { id, tags: [], folders: [], favorite: false });
}

const open = (r, preview, extra) => openTab({ type: 'file', id: r.id, title: r.name, kind: r.kind, category: r.category }, { preview, ...extra });

async function select(i, e = {}) {
  const r = rows.get(i);
  if (!r) return;
  if (e.shiftKey && anchor >= 0) {
    const ids = await api('ids');
    S.selection = new Set(ids.slice(Math.min(anchor, i), Math.max(anchor, i) + 1));
  } else if (e.metaKey || e.ctrlKey) { if (!S.selection.delete(r.id)) S.selection.add(r.id); anchor = i; }
  else { S.selection = new Set([r.id]); anchor = i; }
  cursor = i;
  paint();
  if (S.selection.size === 1 && S.selection.has(r.id)) open(r, true, { focus: false });
  fire('selection');
}
export async function selectAll() { S.selection = new Set(await api('ids')); paint(); fire('selection'); }

function context(e, i) {
  const r = rows.get(i);
  if (!S.selection.has(r.id)) { S.selection = new Set([r.id]); anchor = cursor = i; paint(); fire('selection'); }
  const one = S.selection.size === 1, run = (work) => async () => work(await fullRows());
  menu(e, [one && { icon: 'go-to-file', text: 'In neuem Tab öffnen', keys: '↩', run: () => open(r, false) }, one && { icon: 'split-horizontal', text: 'Daneben öffnen', run: () => open(r, false, { split: true }) },
    one && { icon: 'link-external', text: 'Im Standardprogramm öffnen', run: () => shell('open_file', { id: r.id, reveal: false }) }, one && { icon: 'folder-opened', text: 'Im Finder zeigen', run: () => shell('open_file', { id: r.id, reveal: true }) }, null,
    { icon: 'tag', text: 'Tags …', keys: 'T', run: run(act.pickTags) }, { icon: 'bookmark', text: 'Kategorie …', keys: 'K', run: run(act.pickCategory) }, { icon: 'folder', text: 'Ordner …', keys: 'O', run: run(act.pickFolders) },
    S.query.scope === 'folder' && { icon: 'close', text: 'Aus diesem Ordner nehmen', run: () => act.assign([...S.selection], { remove_folders: [S.query.id] }, 'Aus Ordner entfernt') },
    { icon: 'star-empty', text: r.favorite ? 'Kein Favorit mehr' : 'Favorit', keys: 'F', run: run(act.toggleFavorite) }, { icon: 'calendar', text: 'Frist …', run: run(act.pickDue) }, { icon: 'organization', text: 'Absender …', run: run(pickSender) }, !one && { icon: 'link', text: 'Miteinander verknüpfen', run: run(linkAll) }, null,
    allPdf() && !r.missing && { icon: 'files', text: one ? 'PDF-Seiten bearbeiten …' : 'PDFs zusammenfügen …', run: run(startPages) },
    one && { icon: 'wand', text: 'Regel aus dieser Datei …', run: () => openTab({ type: 'rule', id: 0, seed: r }) }, one && { icon: 'copy', text: 'Pfad kopieren', run: () => navigator.clipboard.writeText(r.path) }, one && !r.mailbox && { icon: 'eye-closed', text: r.ext ? `Alle .${r.ext}-Dateien ausblenden` : 'Dateien ohne Endung ausblenden', run: () => hideExt(r.ext) }, null,
    S.data.archive && (!r.mailbox || r.attachment_count || !one) && { icon: 'archive', text: one && r.mailbox ? 'Anhänge in Ablage kopieren …' : 'In die Ablage legen …', run: run(fileAway) },
    r.propose && { icon: 'close', text: 'Nicht mehr zur Ablage vorschlagen', run: () => api('filing_refuse', { ids: [...S.selection], on: true }) },
    one && !r.missing && !r.mailbox && { icon: 'move', text: 'Original verschieben …', run: () => act.moveOriginal(r) }]);
}

async function keys(e) {
  const cols = paint.cols || 1, step = { ArrowDown: cols, ArrowUp: -cols, ArrowRight: layout.gallery ? 1 : 0, ArrowLeft: layout.gallery ? -1 : 0, PageDown: 15 * cols, PageUp: -15 * cols, Home: -1e9, End: 1e9 }[e.key];
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  if (step) {
    e.preventDefault();
    const to = Math.max(0, Math.min(total - 1, cursor + step));
    await need(to, to + 1);
    const high = layout.gallery ? 176 : heightOf(), top = Math.floor(to / cols) * high;
    if (top < box.scrollTop) box.scrollTop = top; else if (top + high > box.scrollTop + box.clientHeight) box.scrollTop = top + high - box.clientHeight;
    return select(to, { shiftKey: e.shiftKey });
  }
  const run = { Enter: () => rows.get(cursor) && open(rows.get(cursor), false), Escape: () => { S.selection.clear(); paint(); fire('selection'); }, t: () => fullRows().then(act.pickTags), k: () => fullRows().then(act.pickCategory), o: () => fullRows().then(act.pickFolders), f: () => fullRows().then(act.toggleFavorite) }[e.key.length === 1 ? e.key.toLowerCase() : e.key];
  if (run && (S.selection.size || e.key === 'Enter')) { e.preventDefault(); run(); }
}

export const focusList = () => box?.focus();
export const summaryText = () => (bills() ? [plural(total, 'Rechnung', 'Rechnungen'), ...Object.entries(sums).map(([currency, cents]) => money(cents, currency))].join(', ') : `${plural(total, 'Datei', 'Dateien')}, ${size(bytes)}`);
on('query', () => load());
