// Geöffnete Dokumente: Gruppen nebeneinander, darin Tabs. Ein Klick öffnet eine Vorschau (kursiv), Doppelklick heftet an.
import { $, color, h, icon, menu, tool, typeIcon } from './dom.js';
import { api, categoryColor, fire, layout, on, S, saveLayout, shell } from './store.js';
import * as act from './actions.js';
import { viewFor } from './viewers.js';
import { ruleView } from './rules.js';
import { settingsView } from './settings.js';

let groups = [{ tabs: [], active: null }];
let focus = 0;
const keyOf = (t) => `${t.type}:${t.id ?? ''}:${t.index ?? ''}`;
export const activeTab = () => groups[focus]?.active;
export const currentFile = () => { const t = activeTab(); return t && (t.type === 'file' || t.type === 'attachment') ? t.id : null; };

export function openTab(spec, { preview = false, split = false } = {}) {
  if (split && groups.length < 3) { groups.splice(focus + 1, 0, { tabs: [], active: null }); focus++; }
  const group = groups[focus];
  const key = spec.type === 'rule' && !spec.id ? `rule:new${Date.now()}` : keyOf(spec);
  let tab = group.tabs.find((t) => t.key === key);
  if (tab) { if (!preview) tab.preview = false; }
  else {
    tab = { ...spec, key, preview };
    const old = group.tabs.findIndex((t) => t.preview);
    if (preview && old >= 0) { drop(group.tabs[old]); group.tabs[old] = tab; }
    else group.tabs.splice(group.tabs.indexOf(group.active) + 1, 0, tab);
  }
  group.active = tab;
  draw();
  fire('tab');
}

function drop(tab) { tab.view?.close?.(); tab.view?.node.remove(); tab.view = null; }

async function closeTab(group, tab) {
  if (tab.dirty) {
    const { ask } = await import('./dom.js');
    if (!(await ask({ title: 'Änderungen verwerfen?', text: `„${titleOf(tab)}“ ist noch nicht gespeichert.`, ok: 'Verwerfen', danger: true }))) return;
  }
  const at = group.tabs.indexOf(tab);
  if (at < 0) return;
  group.tabs.splice(at, 1);
  drop(tab);
  if (group.active === tab) group.active = group.tabs[Math.min(at, group.tabs.length - 1)] || null;
  if (!group.tabs.length && groups.length > 1) { groups.splice(groups.indexOf(group), 1); focus = Math.min(focus, groups.length - 1); }
  draw();
  fire('tab');
}
export const closeActive = () => { const t = activeTab(); if (t) closeTab(groups[focus], t); };
export const splitActive = () => { const t = activeTab(); if (t && t.type !== 'rule') openTab({ type: t.type, id: t.id, index: t.index, title: t.title, kind: t.kind, category: t.category }, { split: true }); };
export const findInDocument = () => activeTab()?.view?.find?.();
/** Nächster oder voriger Tab */
export function cycle(step) { const g = groups[focus], n = g.tabs.length; if (n > 1) { g.active = g.tabs[(g.tabs.indexOf(g.active) + step + n) % n]; draw(); fire('tab'); } }

const titleOf = (t) => t.type === 'settings' ? 'Einstellungen' : t.type === 'rule' ? (S.data.rules.find((r) => r.id === t.id)?.name || t.title || 'Neue Regel') : t.title;
const leadOf = (t) => t.type === 'settings' ? icon('settings-gear') : t.type === 'rule' ? icon('wand') : t.type === 'attachment' ? icon('attach') : typeIcon(t.kind);

function build(tab, group) {
  const change = (patch) => { Object.assign(tab, patch); draw(); };
  const close = () => { tab.dirty = false; closeTab(group, tab); };
  if (tab.type === 'settings') return settingsView();
  if (tab.type === 'rule') return ruleView(tab, change, close);
  return viewFor(tab);
}

export function draw() {
  const root = $('#editor');
  $('#work').classList.toggle('no-docs', groups.every((g) => !g.tabs.length));
  while (root.children.length > groups.length) root.lastChild.remove();
  groups.forEach((group, i) => {
    group.node ||= h('div.group', { onpointerdown: () => { const at = groups.indexOf(group); if (focus !== at) { focus = at; draw(); fire('tab'); } } }, h('div.tabs'), h('div.crumbs'), h('div.stage'));
    if (root.children[i] !== group.node) root.insertBefore(group.node, root.children[i] || null);
    group.node.className = 'group' + (i === focus ? ' focus' : '');
    const [bar, crumbs, stage] = group.node.children, active = group.active;
    bar.replaceChildren(h('div.tabstrip', { onwheel: (e) => { e.currentTarget.scrollLeft += e.deltaY; } }, group.tabs.map((t) => h('div.tab' + (t === active ? '.on' : '') + (t.preview ? '.preview' : '') + (t.dirty ? '.dirty' : ''), {
      title: titleOf(t), style: color(t.type === 'file' && categoryColor(t.category)), draggable: true, onclick: () => { group.active = t; draw(); fire('tab'); }, ondblclick: () => { t.preview = false; draw(); }, onauxclick: (e) => e.button === 1 && closeTab(group, t),
      ondragstart: (e) => e.dataTransfer.setData('application/x-doczilla-tab', t.key), ondragover: (e) => e.dataTransfer.types.includes('application/x-doczilla-tab') && e.preventDefault(),
      ondrop: (e) => { const from = group.tabs.findIndex((x) => x.key === e.dataTransfer.getData('application/x-doczilla-tab')); if (from >= 0) { group.tabs.splice(group.tabs.indexOf(t), 0, ...group.tabs.splice(from, 1)); draw(); } },
      oncontextmenu: (e) => menu(e, [{ icon: 'close', text: 'Schließen', keys: '⌘W', run: () => closeTab(group, t) }, { icon: 'close-all', text: 'Andere schließen', run: async () => { for (const x of [...group.tabs]) if (x !== t) await closeTab(group, x); } }, null, { icon: 'split-horizontal', text: 'Ansicht teilen', run: () => { group.active = t; splitActive(); } }]) },
      leadOf(t), h('span.cut', titleOf(t)), h('button.x', { ariaLabel: 'Tab schließen', onclick: (e) => { e.stopPropagation(); closeTab(group, t); } }, icon(t.dirty ? 'circle-filled' : 'close'))))),
      active ? h('div.tabtools', active.type === 'file' && tool('link-external', 'Im Standardprogramm öffnen', () => shell('open_file', { id: active.id, reveal: false })), active.type === 'attachment' && tool('desktop-download', 'Anhang sichern …', () => shell('save_attachment', { id: active.id, index: active.index })), tool('split-horizontal', 'Ansicht teilen', splitActive)) : null);
    const parts = active?.dir ? active.dir.split('/').filter(Boolean) : [];
    crumbs.hidden = !parts.length;
    crumbs.replaceChildren(...parts.flatMap((p, n) => [n ? icon('chevron-right') : null, h('span', p)]).filter(Boolean));
    crumbs.title = active?.dir || '';
    if (active && !active.view) { active.view = build(active, group); }
    // Höchstens acht Ansichten im Speicher halten, ungespeicherte Regeln immer.
    group.tabs.filter((t) => t.view && t !== active && !t.dirty).slice(0, -8).forEach(drop);
    for (const t of group.tabs) if (t.view) { if (t.view.node.parentNode !== stage) stage.append(t.view.node); t.view.node.classList.toggle('hidden', t !== active); }
    bar.querySelector('.tab.on')?.scrollIntoView({ inline: 'nearest', block: 'nearest' });
  });
  layout.tabs = groups[0].tabs.filter((t) => t.type === 'file' && !t.preview).map(({ type, id, title, kind, category }) => ({ type, id, title, kind, category }));
  saveLayout();
}

/** Nach Änderungen: Farben, Namen und Pfade der offenen Dateien nachziehen. */
async function refresh() {
  await Promise.all(groups.flatMap((g) => g.tabs).filter((t) => t.type === 'file').map(async (t) => {
    let item;
    try { item = await window.__TAURI__.core.invoke('api', { command: 'item', args: { id: t.id } }); } catch { t.gone = true; return; }
    const changed = t.modified && t.modified !== item.modified;
    Object.assign(t, { title: item.name, category: item.category, dir: item.dir, modified: item.modified });
    if (changed) drop(t); // Datei wurde außerhalb geändert: neu laden
  }));
  for (const g of groups) { g.tabs.filter((t) => t.gone).forEach(drop); g.tabs = g.tabs.filter((t) => !t.gone); if (g.active?.gone) g.active = g.tabs[0] || null; }
  draw();
}
on('data', refresh);
on('tab', async () => {
  const t = activeTab();
  if (t?.type === 'file' && !t.dir) { const item = await api('item', { id: t.id }).catch(() => null); if (item) { t.dir = item.mailbox ? 'Apple Mail' : item.dir; t.modified = item.modified; draw(); } }
});
export function restore() { for (const t of layout.tabs || []) openTab(t); }
