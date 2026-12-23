// Handlungen, die von Menü, Palette, Listen und Seitenleiste gemeinsam genutzt werden.
import { ask, COLORS, KINDS, plural, quickPick, toast } from './dom.js';
import { api, byId, fire, layout, S, saveLayout, shell } from './store.js';

export async function assign(ids, change, label) {
  if (!ids.length) return;
  await api('assign', { ids, label, ...change });
}

const nextColor = (list) => COLORS[S.data[list].length % COLORS.length];
const LABELS = { tag: ['tags', 'Tag'], category: ['categories', 'Kategorie'] };

export async function editLabel(kind, entry) {
  const [list, title] = LABELS[kind];
  const result = await ask({ title: entry ? `${title} bearbeiten` : `${kind === 'tag' ? 'Neuer' : 'Neue'} ${title}`, ok: entry ? 'Übernehmen' : 'Anlegen', name: entry?.name || '', tint: entry?.color || nextColor(list) });
  if (result) return api(`${kind}_save`, { id: entry?.id ?? null, ...result });
}
export async function deleteLabel(kind, entry) {
  const [, title] = LABELS[kind];
  const text = `${entry.count ? `${plural(entry.count, 'Datei verliert', 'Dateien verlieren')} diese Zuordnung. ` : ''}Die Dateien selbst bleiben unverändert.`;
  if (await ask({ title: `${title} „${entry.name}“ löschen?`, text, ok: `${title} löschen`, danger: true })) await api(`${kind}_delete`, { id: entry.id });
}
export async function editFolder(entry, parent = null) {
  const inside = byId('folders', parent);
  const result = await ask({ title: entry ? 'Ordner umbenennen' : inside ? `Neuer Ordner in „${inside.name}“` : 'Neuer Ordner', ok: entry ? 'Umbenennen' : 'Anlegen', name: entry?.name || '',
    text: entry ? undefined : 'Der Ordner existiert nur in DocZilla. Auf der Festplatte ändert sich nichts.' });
  if (result) return api('folder_save', { id: entry?.id ?? null, name: result.name, parent: entry ? entry.parent : parent });
}
export async function deleteFolder(entry) {
  if (await ask({ title: `Ordner „${entry.name}“ löschen?`, text: 'Unterordner werden mit gelöscht. Die Dateien darin bleiben an ihrem Speicherort und in DocZilla erhalten.', ok: 'Ordner löschen', danger: true }))
    await api('folder_delete', { id: entry.id });
}

export function folderPath(folder) {
  const names = [];
  for (let f = folder, n = 0; f && n < 30; f = byId('folders', f.parent), n++) names.unshift(f.name);
  return names;
}

const chosen = (ids) => ids.length === 1 ? '1 Datei' : `${ids.length} Dateien`;
/** Tags bzw. Ordner umschalten. `rows` sind die betroffenen Dateien. */
export function pickTags(rows) {
  const ids = rows.map((r) => r.id);
  quickPick({ placeholder: `Tags für ${chosen(ids)}`, multi: true, createText: 'Tag anlegen',
    items: S.data.tags.map((t) => ({ text: t.name, color: t.color, on: rows.every((r) => r.tags.includes(t.id)), run: (on) => assign(ids, on ? { add_tags: [t.id] } : { remove_tags: [t.id] }, on ? `Tag „${t.name}“ vergeben` : `Tag „${t.name}“ entfernt`) })),
    create: async (name) => {
      const tint = nextColor('tags'), id = await api('tag_save', { id: null, name, color: tint });
      await assign(ids, { add_tags: [id] }, `Tag „${name}“ vergeben`);
      return { text: name, color: tint, run: (on) => assign(ids, on ? { add_tags: [id] } : { remove_tags: [id] }, 'Tag geändert') };
    } });
}
export function pickFolders(rows) {
  const ids = rows.map((r) => r.id);
  quickPick({ placeholder: `Ordner für ${chosen(ids)}`, multi: true, createText: 'Ordner anlegen',
    items: S.data.folders.map((f) => ({ text: f.name, detail: folderPath(f).slice(0, -1).join(' / '), icon: 'folder', on: rows.every((r) => r.folders.includes(f.id)),
      run: (on) => assign(ids, on ? { add_folders: [f.id] } : { remove_folders: [f.id] }, on ? `In „${f.name}“ gezeigt` : `Aus „${f.name}“ entfernt`) })),
    create: async (name) => {
      const id = await api('folder_save', { id: null, name, parent: null });
      await assign(ids, { add_folders: [id] }, `In „${name}“ gezeigt`);
      return { text: name, icon: 'folder', run: (on) => assign(ids, on ? { add_folders: [id] } : { remove_folders: [id] }, 'Ordner geändert') };
    } });
}
export function pickCategory(rows) {
  const ids = rows.map((r) => r.id);
  quickPick({ placeholder: `Kategorie für ${chosen(ids)}`, createText: 'Kategorie anlegen',
    items: [...S.data.categories.map((c) => ({ text: c.name, color: c.color, rider: true, detail: rows.every((r) => r.category === c.id) ? 'aktuell' : '', run: () => assign(ids, { category: c.id }, `Kategorie „${c.name}“`) })),
      { text: 'Keine Kategorie', icon: 'circle-slash', run: () => assign(ids, { category: null }, 'Kategorie entfernt') },
      { text: 'Regeln entscheiden lassen', icon: 'wand', run: () => assign(ids, { category: 'auto' }, 'Kategorie nach Regeln') }],
    create: async (name) => assign(ids, { category: await api('category_save', { id: null, name, color: nextColor('categories') }) }, `Kategorie „${name}“`) });
}
export function pickDue(rows) {
  const ids = rows.map((r) => r.id);
  const inDays = (n) => { const d = new Date(); d.setDate(d.getDate() + n); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`; };
  const show = (iso) => iso.split('-').reverse().join('.');
  quickPick({ placeholder: 'Frist wählen oder als TT.MM.JJJJ eingeben', items: (text) => {
    const typed = text.match(/^(\d{1,2})\.(\d{1,2})\.(\d{4})$/);
    const real = typed && new Date(typed[3], typed[2] - 1, typed[1]).getMonth() === typed[2] - 1;
    const list = real ? [[`${typed[3]}-${typed[2].padStart(2, '0')}-${typed[1].padStart(2, '0')}`, 'Frist setzen']] : [[inDays(1), 'Morgen'], [inDays(7), 'In einer Woche'], [inDays(14), 'In zwei Wochen'], [inDays(30), 'In 30 Tagen'], [inDays(90), 'In 90 Tagen']];
    return [...list.map(([iso, name]) => ({ text: name, detail: show(iso), icon: 'calendar', run: () => assign(ids, { due: iso }, `Frist ${show(iso)}`) })),
      { text: 'Keine Frist', icon: 'circle-slash', run: () => assign(ids, { due: null }, 'Frist entfernt') }];
  } });
}
export const toggleFavorite = (rows) => { const on = !rows.every((r) => r.favorite); return assign(rows.map((r) => r.id), { favorite: on }, on ? 'Favorit' : 'Kein Favorit mehr'); };

export async function moveOriginal(row) {
  const target = await shell('move_original', { id: row.id });
  if (target) toast(`Original verschoben nach ${target}`);
}
export async function undo() {
  const label = await api('undo');
  toast(label ? `Rückgängig gemacht: ${label}` : 'Es gibt nichts rückgängig zu machen.');
}
export async function addSource() { if (await shell('add_source')) toast('Speicherort wird eingelesen.'); }
export async function rescan() { await api('scan'); toast('Speicherorte sind auf dem neuesten Stand.'); }
export async function saveAs(what) { const path = await shell('save_as', { what }); if (path) toast(`Gesichert: ${path}`); }

/** Filter zurücksetzen, zum Beispiel bevor eine gespeicherte Suche ihre eigenen setzt */
export const NO_FILTER = { text: '', kinds: [], categories: [], tags: [], days: null, senders: [], day_from: null, day_to: null };

export function setScope(scope, id = null, extra = {}) {
  Object.assign(S.query, { scope, id, ...extra });
  S.selection.clear();
  fire('query');
}
export async function saveSearch() {
  const result = await ask({ title: 'Suche speichern', text: 'Suchtext, Filter und Bereich werden gemerkt. Neue passende Dateien erscheinen automatisch.', name: S.query.text || 'Neue Suche', ok: 'Speichern' });
  if (result) await api('search_save', { name: result.name, query: S.query });
}
export async function findDuplicates() {
  const { groups, wasted } = await api('duplicates');
  if (groups) setScope('duplicates');
  toast(groups ? `${plural(groups, 'Gruppe', 'Gruppen')} mit gleichem Inhalt, ${Math.round(wasted / 1e6).toLocaleString('de-DE')} MB mehrfach belegt.` : 'Keine Dateien mit gleichem Inhalt gefunden.');
}
export async function validate(deep = false) {
  Object.assign(layout, { panel: true, panelTab: 'problems' });
  S.checking = true;
  saveLayout(); fire('layout'); fire('panel');
  try { S.report = await api('validate', { deep }); } finally { S.checking = false; fire('panel'); fire('status'); }
}
export function setTheme(theme) {
  layout.theme = theme; saveLayout();
  const dark = theme === 'dark' || (theme === 'auto' && matchMedia('(prefers-color-scheme: dark)').matches);
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  fire('theme');
}
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => layout.theme === 'auto' && setTheme('auto'));
export const kindName = (kind) => (KINDS[kind] || KINDS.other)[0];
