import { $, color, h, icon, menu, number, size, tool, typeIcon, day, debounce } from './dom.js';
import { api, byId, fire, layout, on, S, saveLayout } from './store.js';
import * as act from './actions.js';
import { openTab } from './editor.js';
import { connectMail, disconnectMail, mailbox } from './mailbox.js';

const AREAS = [['files', 'files', 'Dateien'], ['rules', 'wand', 'Regeln'], ['mail', 'mail', 'E-Mail-Anhänge']];

export function drawActivity() {
  const area = ([id, symbol, title]) => h('button' + (layout.sidebar && layout.side === id ? '.on' : ''), { title, ariaLabel: title, onclick: () => {
    if (layout.side === id && layout.sidebar) layout.sidebar = false; else Object.assign(layout, { side: id, sidebar: true });
    saveLayout(); fire('layout');
  } }, icon(symbol));
  const problems = S.report?.problems.length;
  $('#activity').replaceChildren(...AREAS.map(area), h('button', { title: 'Dubletten suchen', ariaLabel: 'Dubletten suchen', onclick: act.findDuplicates }, icon('copy')), h('div.gap'),
    h('button', { title: 'Datenbank prüfen', ariaLabel: 'Datenbank prüfen', onclick: () => act.validate() }, icon('database'), problems ? h('span.badge', problems) : null),
    h('button', { title: 'Einstellungen', ariaLabel: 'Einstellungen', onclick: () => openTab({ type: 'settings' }) }, icon('settings-gear')));
}

export function drawSidebar() {
  if (!S.data) return;
  const keep = $('#sidebar .sidescroll')?.scrollTop || 0;
  const head = (title, ...tools) => h('div.sidehead', h('span.grow', title), tools);
  const views = { files, rules, mail };
  $('#sidebar').replaceChildren(...(views[layout.side] || files)(head));
  const scroll = $('#sidebar .sidescroll');
  if (scroll) scroll.scrollTop = keep;
}

/** Ziel für Dateien, die aus der Liste gezogen werden. */
function dropTarget(node, change, label) {
  node.ondragover = (e) => { if (e.dataTransfer.types.includes('application/x-doczilla')) { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; node.classList.add('drop'); } };
  node.ondragleave = () => node.classList.remove('drop');
  node.ondrop = (e) => {
    e.preventDefault(); node.classList.remove('drop');
    const ids = JSON.parse(e.dataTransfer.getData('application/x-doczilla') || '[]');
    act.assign(ids, change, label);
  };
  return node;
}

function node({ scope, id = null, name, count, lead, depth = 0, twist, context, title, off, click }) {
  const active = S.query.scope === scope && S.query.id === id && scope;
  return h('button.node' + (active ? '.on' : '') + (off ? '.off' : ''), { title: title || name, style: { '--depth': depth }, onclick: click || (() => act.setScope(scope, id)), oncontextmenu: context },
    h('span.twist', twist), lead, h('span.cut', name), count ? h('span.count', number(count)) : null);
}

function section(key, title, tools, rows, empty) {
  const closed = layout.closed[key];
  return h('div.section', h('header', h('button.title', { ariaExpanded: String(!closed), onclick: () => { layout.closed[key] = !closed; saveLayout(); drawSidebar(); } }, icon(closed ? 'chevron-right' : 'chevron-down'), title), tools),
    closed ? null : rows.length ? rows : empty ? h('div.sideempty', empty) : null);
}

function files(head) {
  const d = S.data, c = d.counts;
  const library = [['all', 'Alle Dateien', 'library', c.all], ['recent', 'Zuletzt geändert', 'history', c.recent], ['favorites', 'Favoriten', 'star-full', c.favorites],
    ['due', 'Fristen', 'calendar', c.due], ['invoices', 'Rechnungen', 'credit-card', c.invoices], ...(d.archive && c.filing ? [['filing', 'Vorschläge zur Ablage', 'archive', c.filing]] : []), ['unsorted', 'Nicht zugeordnet', 'inbox', c.unsorted], ...(mailbox() ? [['mail', 'Apple Mail', 'mail', c.mail]] : []), ...(c.missing ? [['missing', 'Fehlende Dateien', 'warning', c.missing]] : [])]
    .map(([scope, name, symbol, count]) => node({ scope, name, count, lead: icon(symbol), click: () => act.setScope(scope, null, scope === 'due' ? { sort: 'due', desc: false } : scope === 'invoices' ? { sort: 'billed', desc: true } : {}) }));

  const tree = (parent, depth) => d.folders.filter((f) => f.parent === parent).flatMap((f) => {
    const children = d.folders.some((x) => x.parent === f.id), key = `folder${f.id}`, closed = layout.closed[key];
    const twist = children && h('span', { onclick: (e) => { e.stopPropagation(); layout.closed[key] = !closed; saveLayout(); drawSidebar(); } }, icon(closed ? 'chevron-right' : 'chevron-down'));
    const row = dropTarget(node({ scope: 'folder', id: f.id, name: f.name, count: f.count, depth, twist, lead: icon(children && !closed ? 'folder-opened' : 'folder'), context: (e) => menu(e, [
      { icon: 'new-folder', text: 'Neuer Unterordner', run: () => act.editFolder(null, f.id) }, { icon: 'edit', text: 'Umbenennen', run: () => act.editFolder(f) },
      f.parent !== null && { icon: 'arrow-up', text: 'Auf oberste Ebene', run: () => api('folder_save', { id: f.id, name: f.name, parent: null }) }, null, { icon: 'trash', text: 'Ordner löschen …', run: () => act.deleteFolder(f) }]) }),
      { add_folders: [f.id] }, `In „${f.name}“ gezeigt`);
    // Ordner lassen sich ineinander ziehen.
    row.draggable = true;
    row.ondragstart = (e) => e.dataTransfer.setData('application/x-doczilla-folder', String(f.id));
    const over = row.ondragover, drop = row.ondrop;
    row.ondragover = (e) => { if (e.dataTransfer.types.includes('application/x-doczilla-folder')) { e.preventDefault(); row.classList.add('drop'); } else over(e); };
    row.ondrop = (e) => {
      const moved = byId('folders', Number(e.dataTransfer.getData('application/x-doczilla-folder')));
      if (!moved) return drop(e);
      e.preventDefault(); row.classList.remove('drop');
      if (moved.id !== f.id) api('folder_save', { id: moved.id, name: moved.name, parent: f.id }).catch(() => {});
    };
    return [row, ...(closed ? [] : tree(f.id, depth + 1))];
  });

  const label = (kind, entry, lead, change, text) => dropTarget(node({ scope: kind, id: entry.id, name: entry.name, count: entry.count, lead, context: (e) => menu(e, [
    { icon: 'edit', text: 'Bearbeiten …', run: () => act.editLabel(kind, entry) }, null, { icon: 'trash', text: 'Löschen …', run: () => act.deleteLabel(kind, entry) }]) }), change, text);

  return [head('Dateien', tool('refresh', 'Speicherorte neu einlesen', act.rescan)), h('div.sidescroll',
    section('library', 'Bibliothek', null, library),
    section('folders', 'Ordner', tool('new-folder', 'Neuer Ordner', () => act.editFolder()), tree(null, 0), ['Baue dir eine eigene Struktur. ', h('button', { onclick: () => act.editFolder() }, 'Ordner anlegen')]),
    section('categories', 'Kategorien', tool('add', 'Neue Kategorie', () => act.editLabel('category')), d.categories.map((x) => label('category', x, h('i.rider', { style: color(x.color) }), { category: x.id }, `Kategorie „${x.name}“`)), 'Noch keine Kategorien'),
    section('tags', 'Tags', tool('add', 'Neuer Tag', () => act.editLabel('tag')), d.tags.map((x) => label('tag', x, h('i.dot', { style: color(x.color) }), { add_tags: [x.id] }, `Tag „${x.name}“ vergeben`)), ['Tags lassen sich frei kombinieren. ', h('button', { onclick: () => act.editLabel('tag') }, 'Tag anlegen')]),
    d.searches.length ? section('searches', 'Gespeicherte Suchen', null, d.searches.map((s) => h('button.node', { title: s.name, onclick: () => { Object.assign(S.query, structuredClone(act.NO_FILTER), s.query); $('#search').value = s.query.text || ''; act.setScope(s.query.scope, s.query.id); },
      oncontextmenu: (e) => menu(e, [{ icon: 'trash', text: 'Suche löschen', run: () => api('search_delete', { id: s.id }) }]) }, h('span.twist'), icon('search'), h('span.cut', s.name)))) : null,
    section('sources', 'Speicherorte', tool('add', 'Speicherort hinzufügen', act.addSource), d.sources.map((s) => node({ scope: 'source', id: s.id, name: s.name, count: s.count, off: s.offline, title: s.offline ? `${s.path} (nicht erreichbar)` : s.path, lead: icon(s.offline ? 'warning' : s.mailbox ? 'mail' : s.path === d.archive ? 'archive' : 'root-folder'),
      context: (e) => menu(e, [{ icon: 'close', text: 'Aus DocZilla entfernen', run: () => (s.mailbox ? disconnectMail() : api('source_remove', { id: s.id })) }]) })), [h('button', { onclick: act.addSource }, 'Speicherort hinzufügen')]))];
}

function rules(head) {
  const list = S.data.rules;
  const order = (from, to) => { const ids = list.map((r) => r.id); ids.splice(to, 0, ...ids.splice(from, 1)); return api('rule_order', { ids }); };
  return [head('Regeln', tool('add', 'Neue Regel', () => openTab({ type: 'rule', id: 0 }))), h('div.sidescroll',
    list.map((r, i) => h('button.node' + (r.enabled ? '' : '.off'), { title: r.name, draggable: true, onclick: () => openTab({ type: 'rule', id: r.id }),
      ondragstart: (e) => e.dataTransfer.setData('application/x-doczilla-rule', String(i)), ondragover: (e) => e.dataTransfer.types.includes('application/x-doczilla-rule') && e.preventDefault(),
      ondrop: (e) => order(Number(e.dataTransfer.getData('application/x-doczilla-rule')), i),
      oncontextmenu: (e) => menu(e, [{ icon: 'list-filter', text: 'Betroffene Dateien zeigen', run: () => act.setScope('rule', r.id) }, { icon: r.enabled ? 'debug-pause' : 'play', text: r.enabled ? 'Anhalten' : 'Einschalten', run: () => api('rule_save', { rule: { ...r, enabled: !r.enabled } }) },
        i > 0 && { icon: 'arrow-up', text: 'Nach oben', run: () => order(i, i - 1) }, i < list.length - 1 && { icon: 'arrow-down', text: 'Nach unten', run: () => order(i, i + 1) }, null, { icon: 'trash', text: 'Regel löschen', run: () => api('rule_delete', { id: r.id }) }]) },
      h('span.twist'), icon(r.enabled ? 'wand' : 'debug-pause'), h('span.cut', r.name), h('span.count', number(r.count)))),
    h('div.sideempty', { style: { 'padding-top': '10px' } }, list.length ? 'Setzen mehrere Regeln eine Kategorie, gilt die oberste. Zum Umsortieren ziehen.' : ['Regeln vergeben Tags, Kategorien und Ordner automatisch. ', h('button', { onclick: () => openTab({ type: 'rule', id: 0 }) }, 'Erste Regel anlegen')]))];
}

let mailText = '';
function mail(head) {
  const list = h('div.sidescroll');
  const load = async () => {
    const parts = await api('attachments', { text: mailText });
    list.replaceChildren(...(parts.length ? parts.map((p) => h('button.node', { title: `${p.name}\naus ${p.mail}`, style: { height: '40px', 'padding-left': '14px' }, onclick: () => openTab({ type: 'attachment', id: p.file, index: p.index, title: p.name, kind: p.kind }, { preview: true }) },
      typeIcon(p.kind), h('span.grow', h('div.cut', p.name), h('div.cut.soft', { style: { 'font-size': '11.5px' } }, p.mail)), h('span.count', day(p.modified).split(' ')[0])))
      : [h('div.sideempty', mailText ? 'Kein Anhang passt zur Suche.' : ['Hier erscheinen Anhänge aus E-Mails in deinen Speicherorten. ', mailbox() ? 'Dein Postfach wird noch gelesen.' : h('button', { onclick: connectMail }, 'Apple Mail verbinden')])]));
  };
  load();
  return [head('E-Mail-Anhänge'), h('div', { style: { padding: '0 12px 8px' } }, h('input', { type: 'search', placeholder: 'Anhänge filtern', value: mailText, style: { width: '100%' }, oninput: debounce((e) => { mailText = e.target.value; load(); }, 150) })), list];
}

on('data', () => { drawActivity(); if (!$('#sidebar').contains(document.activeElement) || document.activeElement.tagName !== 'INPUT') drawSidebar(); });
on('query', () => { if (layout.side === 'files') drawSidebar(); });
on('layout', () => { drawActivity(); drawSidebar(); });
on('status', drawActivity);
