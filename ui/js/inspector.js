import { $, color, day, dueText, h, icon, isoDay, moment, money, plural, size, tool, typeIcon } from './dom.js';
import { api, byId, on, S, shell } from './store.js';
import * as act from './actions.js';
import { currentFile, openTab } from './editor.js';
import { suggestionsFor } from './suggest.js';
import { invoiceBlock } from './invoice.js';
import { documentBlock, fieldsBlock, linksBlock, similarFor } from './facts.js';
import { fileAttachment, fileAway } from './filing.js';

let turn = 0, shown = null, pending = null;

/** Notiz sichern, bevor eine andere Datei gezeigt wird. */
function flush() { if (pending) { const { id, note } = pending; pending = null; act.assign([id], { note }, 'Notiz geändert'); } }

export async function drawInspector() {
  const root = $('#inspector'), mine = ++turn;
  const id = S.selection.size === 1 ? [...S.selection][0] : currentFile();
  if (id !== shown) flush();
  if (S.selection.size > 1) { shown = null; return root.replaceChildren(h('div.prop', h('h2', `${S.selection.size} Dateien ausgewählt`), h('p.note', 'Tags, Kategorie und Ordner vergibst du unter der Liste oder mit T, K und O.'))); }
  if (!id) { shown = null; return root.replaceChildren(h('div.prop', h('p.note', { style: { margin: 0 } }, 'Wähle eine Datei, um Tags, Kategorie, Ordner, Frist und Notiz zu bearbeiten.'))); }
  let item;
  try { item = await window.__TAURI__.core.invoke('api', { command: 'item', args: { id } }); } catch { shown = null; return root.replaceChildren(); }
  if (mine !== turn) return;
  // Während des Tippens nicht unter den Fingern austauschen.
  if (id === shown && root.contains(document.activeElement) && (document.activeElement.tagName === 'TEXTAREA' || document.activeElement.closest('.bill, .facts input'))) return;
  shown = id;
  // Kommt nach, damit die Eigenschaften nie auf das Vergleichen warten.
  const hints = h('div');
  suggestionsFor(id).then((node) => { if (mine === turn && node) hints.replaceWith(node); });
  const similar = h('div');
  similarFor(id).then((node) => { if (mine === turn) { if (node) similar.replaceWith(node); else similar.remove(); } });
  const ids = [id], category = byId('categories', item.category);
  const chip = (entry, byRule, lead, remove) => h('span.chip' + (byRule ? '.rule' : ''), { title: byRule ? 'Von einer Regel vergeben' : '', style: color(entry.color) }, lead, entry.name, h('button.x', { ariaLabel: `${entry.name} entfernen`, onclick: remove }, icon('close')));
  const note = h('textarea', { value: item.note, placeholder: 'Notiz hinzufügen', ariaLabel: 'Notiz', oninput: () => { pending = { id, note: note.value }; }, onblur: flush });
  const states = ['Text wird noch erfasst', 'Inhalt durchsuchbar', 'Enthält keinen durchsuchbaren Text', 'Inhalt nicht lesbar', 'Texterkennung steht noch aus'];
  const rules = item.rules.map((r) => byId('rules', r)).filter(Boolean);
  root.replaceChildren(...[
    h('div.prop', h('div', { style: { display: 'flex', gap: '8px' } }, typeIcon(item.kind), h('h2.grow', item.name), tool(item.favorite ? 'star-full' : 'star-empty', 'Favorit', () => act.toggleFavorite([item]), item.favorite)),
      item.missing ? h('p.note', 'Diese Datei fehlt an ihrem Speicherort. Deine Angaben sind noch gespeichert.') : null, item.cloud ? h('p.note', 'Liegt nur in iCloud. Beim Öffnen lädt macOS sie herunter.') : null),
    item.misfit ? h('div.prop', h('p.note', { style: { margin: '0 0 6px' } }, `Liegt in der Ablage unter „${item.misfit}“. Das passt nicht mehr zur Kategorie.`), h('button.btn.slim', { onclick: () => fileAway([item]) }, 'Umlagern …')) : null,
    item.propose ? h('div.prop', h('p.note', { style: { margin: '0 0 6px' } }, 'Eine Regel schlägt vor, das in die zentrale Ablage zu legen.'), h('div.btnrow', h('button.btn.slim', { onclick: () => fileAway([item]) }, 'Prüfen und ablegen …'), h('button.btn.slim', { onclick: () => api('filing_refuse', { ids, on: true }) }, 'Nein'))) : null,
    documentBlock(item),
    hints,
    h('div.prop', h('h3', 'Kategorie'), h('button.pickline', { onclick: () => act.pickCategory([item]) }, h('i.rider', { style: color(category?.color) }), h('span.grow.cut' + (category ? '' : '.soft'), category?.name || 'Keine'), icon('chevron-down')),
      item.category_by_rule ? h('p.note', 'Von einer Regel gesetzt') : item.category_manual ? h('p.note', h('button.linkish', { onclick: () => act.assign(ids, { category: 'auto' }, 'Kategorie nach Regeln') }, 'Wieder Regeln entscheiden lassen')) : null),
    h('div.prop', h('h3', 'Tags', tool('add', 'Tags bearbeiten', () => act.pickTags([item]))), h('div.chips', item.tags.map((t) => byId('tags', t)).filter(Boolean).map((t) => chip(t, item.rule_tags.includes(t.id), h('i.dot'), () => act.assign(ids, { remove_tags: [t.id] }, `Tag „${t.name}“ entfernt`)))), item.tags.length ? null : h('span.soft', 'Keine')),
    h('div.prop', h('h3', 'Ordner', tool('add', 'Ordner wählen', () => act.pickFolders([item]))), h('div.chips', item.folders.map((f) => byId('folders', f)).filter(Boolean).map((f) => chip({ ...f, name: act.folderPath(f).join(' / ') }, item.rule_folders.includes(f.id), icon('folder'), () => act.assign(ids, { remove_folders: [f.id] }, `Aus „${f.name}“ entfernt`)))), item.folders.length ? null : h('span.soft', 'Keine')),
    h('div.prop', h('h3', 'Frist', item.due ? tool('close', 'Frist entfernen', () => act.assign(ids, { due: null }, 'Frist entfernt')) : null),
      item.due ? [h('button.pickline', { style: { padding: '0 8px' }, onclick: () => act.pickDue([item]) }, icon('calendar'), item.due.split('-').reverse().join('.')), h('label.note', { style: { display: 'flex', gap: '6px' } }, h('input', { type: 'checkbox', checked: item.due_done, onchange: (e) => act.assign(ids, { due_done: e.target.checked }, 'Frist erledigt') }), item.due_done ? 'Erledigt' : `Erledigt (${dueText(item.due)})`)] : h('button.linkish', { onclick: () => act.pickDue([item]) }, 'Frist setzen')),
    invoiceBlock(item),
    fieldsBlock(item),
    linksBlock(item),
    similar,
    h('div.prop', h('h3', 'Notiz'), note),
    item.attachments.length ? h('div.prop', h('h3', 'Anhänge'), item.attachments.map((a) => h('div.attline', h('button.node.grow', { style: { 'padding-left': 0 }, onclick: () => openTab({ type: 'attachment', id, index: a.index, title: a.name, kind: a.name.toLowerCase().endsWith('.pdf') ? 'pdf' : 'other' }) }, icon('attach'), h('span.cut', a.name), h('span.count', size(a.size))), S.data.archive && tool('archive', 'In die Ablage kopieren …', () => fileAttachment(id, a.index))))) : null,
    item.from_mail ? h('div.prop', h('h3', 'Aus E-Mail'), h('button.node', { style: { 'padding-left': 0 }, onclick: () => openTab({ type: 'file', id: item.from_mail.id, title: item.from_mail.name, kind: 'mail' }) }, icon('mail'), h('span.cut', item.from_mail.name))) : null,
    rules.length ? h('div.prop', h('h3', rules.length === 1 ? 'Zutreffende Regel' : 'Zutreffende Regeln'), rules.map((r) => h('button.node', { style: { 'padding-left': 0 }, onclick: () => openTab({ type: 'rule', id: r.id }) }, icon('wand'), h('span.cut', r.name)))) : null,
    h('div.prop', h('h3', 'Datei', tool('folder-opened', 'Im Finder zeigen', () => shell('open_file', { id, reveal: true }))), h('dl', h('dt', 'Größe'), h('dd', size(item.size)), h('dt', 'Geändert'), h('dd', moment(item.modified)), h('dt', 'Erstellt'), h('dd', moment(item.created)), h('dt', 'Ort'), h('dd', item.mailbox ? 'Apple Mail' : item.dir), h('dt', 'Suche'), h('dd', states[item.text_state]))),
  ].filter(Boolean));
}
on('selection', drawInspector);
on('tab', drawInspector);
on('data', drawInspector);
addEventListener('beforeunload', flush);
