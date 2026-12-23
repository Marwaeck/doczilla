import { $, debounce, h, icon, number, plural, quickPick, toast, tool } from './dom.js';
import { api, fire, layout, listen, on, S, saveLayout, shell } from './store.js';
import * as act from './actions.js';
import * as list from './list.js';
import { drawInspector } from './inspector.js';
import { closeActive, cycle, draw as drawEditor, findInDocument, openTab, restore, splitActive } from './editor.js';
import './sidebar.js';
import { drawPanel } from './panel.js';
import { checkUpdate, installUpdate, watchUpdates } from './update.js';
import { connectMail } from './mailbox.js';
import { reviewSuggestions } from './suggest.js';
import { taxExport } from './tax.js';
import { editField, linkAll } from './facts.js';
import { startPages } from './pages.js';
import { fileAway, setupArchive, showHistory } from './filing.js';

const mac = /Mac/.test(navigator.platform);
if (!mac) document.querySelector('.lights').style.width = '10px';

const toggle = (key) => () => { layout[key] = !layout[key]; saveLayout(); fire('layout'); };
const search = $('#search');
const focusSearch = () => { document.body.classList.remove('focus-mode'); search.focus(); search.select(); };
const typing = () => /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName);

const COMMANDS = {
  add_source: ['Speicherort hinzufügen …', 'root-folder', act.addSource, '⌘O'], scan: ['Speicherorte neu einlesen', 'refresh', act.rescan, '⌘R'],
  new_folder: ['Neuer Ordner', 'new-folder', () => act.editFolder(), '⌘N'], new_tag: ['Neuer Tag', 'tag', () => act.editLabel('tag')], new_category: ['Neue Kategorie', 'bookmark', () => act.editLabel('category')],
  new_rule: ['Neue Regel', 'wand', () => openTab({ type: 'rule', id: 0 }), '⇧⌘N'], validate: ['Datenbank prüfen', 'database', () => act.validate()], validate_deep: ['Datenbank gründlich prüfen', 'database', () => act.validate(true)],
  duplicates: ['Dubletten suchen', 'copy', act.findDuplicates], backup: ['Datenbank sichern …', 'save-as', () => act.saveAs('backup')], export: ['Aktuelle Liste als CSV exportieren …', 'export', () => act.saveAs('export')],
  file_away: ['Auswahl in die Ablage legen …', 'archive', async () => (S.data.archive || await setupArchive()) && (S.selection.size ? fileAway(await list.fullRows()) : toast('Wähle zuerst Dateien in der Liste aus.'))],
  moves: ['Verlauf der verschobenen Dateien', 'history', showHistory],
  suggestions: ['Vorschläge für Kategorie und Tags durchsehen', 'lightbulb', reviewSuggestions], tax: ['Steuerjahr auswerten: Übersicht als PDF oder Belege als ZIP …', 'file-pdf', taxExport], invoices: ['Rechnungen zeigen', 'credit-card', () => act.setScope('invoices', null, { sort: 'billed', desc: true })], connect_mail: ['Apple Mail verbinden …', 'mail', connectMail],
  pdf_pages: ['PDF-Seiten ordnen, drehen, trennen oder zusammenfügen …', 'files', async () => startPages(S.selection.size ? await list.fullRows() : [])], link: ['Ausgewählte Dokumente verknüpfen', 'link', async () => linkAll(await list.fullRows())], new_field: ['Neues Feld', 'symbol-field', () => editField()],
  update: ['Nach Updates suchen', 'cloud-download', () => checkUpdate()],
  save_search: ['Suche speichern', 'save', act.saveSearch], undo: ['Letzte Zuordnung rückgängig machen', 'discard', act.undo, '⌘Z'], settings: ['Einstellungen', 'settings-gear', () => openTab({ type: 'settings' }), '⌘,'],
  sidebar: ['Seitenleiste ein- oder ausblenden', 'layout-sidebar-left', toggle('sidebar'), '⌘B'], inspector: ['Eigenschaften ein- oder ausblenden', 'layout-sidebar-right', toggle('inspector'), '⌘I'], panel: ['Unteren Bereich ein- oder ausblenden', 'layout-panel', toggle('panel'), '⌘J'],
  split: ['Ansicht teilen', 'split-horizontal', splitActive, '⌥⌘S'], focus_mode: ['Nur Dokument zeigen', 'screen-full', () => document.body.classList.toggle('focus-mode'), '⇧⌘D'], close_tab: ['Tab schließen', 'close', closeActive, '⌘W'],
  find: ['Dateien durchsuchen', 'search', focusSearch, '⇧⌘F'], find_in: ['Im Dokument suchen', 'search', findInDocument, '⌘F'],
  light: ['Helles Farbschema', 'color-mode', () => act.setTheme('light')], dark: ['Dunkles Farbschema', 'color-mode', () => act.setTheme('dark')], auto: ['Farbschema wie macOS', 'color-mode', () => act.setTheme('auto')],
};
const palette = () => quickPick({ placeholder: 'Befehl suchen', items: Object.values(COMMANDS).map(([text, symbol, run, keys]) => ({ text, icon: symbol, run, keys })) });

/** Datei schnell öffnen, ohne die Liste zu verändern. */
const quickOpen = () => quickPick({ placeholder: 'Datei nach Namen öffnen', items: async (text) => {
  const rows = await api('lookup', { query: { scope: 'all', text, sort: 'modified', desc: true }, limit: 40 });
  return rows.map((r) => ({ text: r.name, detail: r.mailbox ? 'Apple Mail' : r.dir, kind: r.kind, run: () => openTab({ type: 'file', id: r.id, title: r.name, kind: r.kind, category: r.category }) }));
} });

function run(id) {
  if (id === 'palette') return palette();
  if (id === 'quick_open') return quickOpen();
  if (id === 'select_all') return typing() ? document.activeElement.select?.() : list.selectAll();
  if (id === 'undo' && typing()) return document.execCommand('undo');
  COMMANDS[id]?.[2]();
}
listen('menu', (e) => run(e.payload));

// Tastatur. Auf dem Mac liefert die Menüleiste diese Kürzel, sonst dieser Zweig.
const KEYS = { 'shift+p': 'palette', p: 'quick_open', b: 'sidebar', i: 'inspector', j: 'panel', w: 'close_tab', n: 'new_folder', 'shift+n': 'new_rule', o: 'add_source', r: 'scan', 'shift+f': 'find', f: 'find_in', z: 'undo', ',': 'settings', 'shift+d': 'focus_mode', a: 'select_all' };
addEventListener('keydown', (e) => {
  if (e.ctrlKey && e.key === 'Tab') { e.preventDefault(); return cycle(e.shiftKey ? -1 : 1); }
  if (e.key === 'Escape' && document.body.classList.contains('focus-mode')) return document.body.classList.remove('focus-mode');
  if (mac || !e.ctrlKey) return;
  const id = KEYS[(e.shiftKey ? 'shift+' : '') + e.key.toLowerCase()];
  if (!id || (typing() && ['z', 'a'].includes(e.key))) return;
  e.preventDefault(); run(id);
});
// Kein Browser-Kontextmenü außer in Textfeldern
addEventListener('contextmenu', (e) => { if (!e.target.closest('input, textarea, .source, .pdfscroll')) e.preventDefault(); });

search.oninput = debounce(() => { S.query.text = search.value; S.selection.clear(); fire('query'); }, 130);
search.onkeydown = (e) => {
  if (e.key === 'Escape') { search.value = ''; S.query.text = ''; fire('query'); list.focusList(); }
  if (e.key === 'ArrowDown' || e.key === 'Enter') { e.preventDefault(); list.focusList(); }
};
search.title = 'Beispiele: miete 2026   "zweite mahnung"   -entwurf   tag:steuer   art:pdf   endung:docx   ordner:finanzen   absender:stadtwerke   jahr:2025   betrag:>100';

// Aufteilung --------------------------------------------------------------------------------------
function applyLayout() {
  for (const [key, id] of [['sidebar', '#sidebar'], ['inspector', '#inspector'], ['panel', '#panel']]) $(id).hidden = !layout[key];
  for (const sash of document.querySelectorAll('[data-sash]')) if (sash.dataset.sash !== 'list') sash.hidden = !layout[sash.dataset.sash];
  for (const [name, value] of Object.entries(layout.sizes)) $(`#${name}`).style[name === 'panel' ? 'height' : 'width'] = `${value}px`;
  $('#layoutbuttons').replaceChildren(tool('layout-sidebar-left', 'Seitenleiste (⌘B)', toggle('sidebar'), layout.sidebar), tool('layout-panel', 'Unterer Bereich (⌘J)', toggle('panel'), layout.panel), tool('layout-sidebar-right', 'Eigenschaften (⌘I)', toggle('inspector'), layout.inspector));
}
on('layout', applyLayout);
for (const sash of document.querySelectorAll('[data-sash]')) {
  const name = sash.dataset.sash, limits = { sidebar: [170, 480], list: [240, 1100], inspector: [210, 480], panel: [90, 620] }[name];
  sash.onpointerdown = (e) => {
    const target = $(`#${name}`), start = name === 'panel' ? e.clientY : e.clientX, from = name === 'panel' ? target.offsetHeight : target.offsetWidth, sign = name === 'panel' || name === 'inspector' ? -1 : 1;
    sash.setPointerCapture(e.pointerId); sash.classList.add('drag');
    // Eingebettete Rahmen würden die Mausbewegung schlucken.
    document.querySelectorAll('iframe').forEach((f) => { f.style.pointerEvents = 'none'; });
    sash.onpointermove = (m) => { layout.sizes[name] = Math.max(limits[0], Math.min(limits[1], from + sign * ((name === 'panel' ? m.clientY : m.clientX) - start))); applyLayout(); };
    sash.onpointerup = sash.onpointercancel = () => { sash.onpointermove = null; sash.classList.remove('drag'); document.querySelectorAll('iframe').forEach((f) => { f.style.pointerEvents = ''; }); saveLayout(); };
  };
  sash.ondblclick = () => { delete layout.sizes[name]; $(`#${name}`).style.width = $(`#${name}`).style.height = ''; saveLayout(); };
}

// Statusleiste ------------------------------------------------------------------------------------
function drawStatus() {
  if (!S.data) return;
  const s = S.data.status, busy = S.progress ? `${S.progress.what}: ${number(S.progress.done)} von ${number(S.progress.total)}` : s.scanning ? 'Speicherorte werden eingelesen' : s.index_left ? `Inhalte werden erfasst, noch ${number(s.index_left)}` : s.ocr_left ? `Texterkennung läuft, noch ${number(s.ocr_left)}` : null;
  const n = S.report?.problems.length;
  $('#status').replaceChildren(...[
    h('button', { title: 'Datenbank prüfen', onclick: () => act.validate() }, icon(S.report ? (n ? 'warning' : 'pass') : 'database'), S.report ? (n ? plural(n, 'Hinweis', 'Hinweise') : 'Datenbank in Ordnung') : 'Datenbank prüfen'),
    busy && h('span', icon('loading'), busy), s.offline.length ? h('button', { onclick: () => act.validate() }, icon('warning'), `${plural(s.offline.length, 'Speicherort', 'Speicherorte')} nicht erreichbar`) : null, h('span.grow'),
    S.update?.update && h('button', { title: 'Neue Version ansehen', onclick: installUpdate }, icon('cloud-download'), `Version ${S.update.update.version} installieren`),
    S.data.undo && h('button', { title: 'Rückgängig machen', onclick: act.undo }, icon('discard'), S.data.undo), h('span.num', list.summaryText()),
    h('button', { title: 'DocZilla liest deine Dateien nur. Verschieben geht ausschließlich über „Original verschieben …“.', onclick: () => openTab({ type: 'settings' }) }, icon('lock'), 'Originale geschützt')].filter(Boolean));
}
on('status', drawStatus); on('query', () => setTimeout(drawStatus, 60)); on('data', drawStatus); on('selection', drawStatus);

// Daten -------------------------------------------------------------------------------------------
S.dataTurn = 0;
let loading = false, again = false;
async function reload() {
  if (loading) { again = true; return; }
  loading = true;
  try {
    S.data = await api('state'); S.dataTurn++;
    search.placeholder = S.data.counts.all ? `${number(S.data.counts.all)} Dateien durchsuchen` : 'Suchen';
    // Bereich zeigt auf Gelöschtes: zurück zu allen Dateien.
    const source = { category: 'categories', tag: 'tags', folder: 'folders', source: 'sources', rule: 'rules' }[S.query.scope];
    if (source && !S.data[source].some((x) => x.id === S.query.id)) Object.assign(S.query, { scope: 'all', id: null });
    fire('data');
    await list.load(true);
  } finally { loading = false; if (again) { again = false; reload(); } }
}
listen('changed', reload);
listen('status', (e) => { if (S.data) { S.data.status = e.payload; drawStatus(); } });
listen('progress', (e) => { S.progress = e.payload; drawStatus(); if (S.checking) drawPanel(); });
listen('error', (e) => toast(e.payload, { bad: true }));

// Klick auf eine Mitteilung zu einer Frist, auch wenn er die App erst gestartet hat
async function openReminder() {
  const id = await shell('clicked_reminder');
  const item = id && await api('item', { id }).catch(() => null);
  if (item) openTab({ type: 'file', id, title: item.name, kind: item.kind, category: item.category });
}
listen('reminder', openReminder);

act.setTheme(layout.theme);
applyLayout();
await reload();
drawEditor(); restore(); drawPanel(); drawInspector();
list.focusList();
document.body.dataset.ready = 'true';
openReminder();
watchUpdates();
