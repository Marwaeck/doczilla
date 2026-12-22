// Vorschläge für Kategorie und Tags. Übernommen wird nur, was du bestätigst.
import { color, h, icon, plural, toast, typeIcon } from './dom.js';
import { api, byId } from './store.js';
import * as act from './actions.js';

const because = (like) => `Ähnlich wie ${like.map((name) => `„${name}“`).join(', ')}`;
const lead = (kind, entry) => h('i', { className: kind === 'category' ? 'rider' : 'dot', style: color(entry.color) });

/** Block für die Eigenschaften einer Datei, leer wenn es nichts vorzuschlagen gibt */
export async function suggestionsFor(id) {
  const hint = await api('suggest', { id }).catch(() => null);
  if (!hint) return null;
  const chip = (kind, entry, take, refuse) => h('span.chip.hint', { style: color(entry.color) }, h('button.take', { title: 'Übernehmen', onclick: take }, icon('add'), lead(kind, entry), entry.name), h('button.x', { title: 'Nicht mehr vorschlagen', ariaLabel: `${entry.name} nicht mehr vorschlagen`, onclick: refuse }, icon('close')));
  const category = byId('categories', hint.category), tags = hint.tags.map((t) => byId('tags', t)).filter(Boolean);
  if (!category && !tags.length) return null;
  return h('div.prop', h('h3', 'Vorschläge'), h('div.chips',
    category && chip('category', category, () => act.assign([id], { category: category.id }, `Kategorie „${category.name}“`), () => act.assign([id], { category: null }, 'Vorschlag abgelehnt')),
    tags.map((t) => chip('tag', t, () => act.assign([id], { add_tags: [t.id] }, `Tag „${t.name}“ vergeben`), () => act.assign([id], { refuse_tags: [t.id] }, 'Vorschlag abgelehnt')))),
    h('p.note', because(hint.like)));
}

/** Alle offenen Vorschläge auf einmal durchsehen */
export async function reviewSuggestions() {
  const { files, more, learned } = await api('suggest_all');
  if (!files.length) return toast(learned < 2 ? 'Ordne zuerst einige Dateien selbst ein. Daraus lernt DocZilla.' : 'Für die übrigen Dateien gibt es gerade keinen sicheren Vorschlag.');
  const before = document.activeElement, off = new Set();
  const go = h('button.btn.main', { type: 'button', onclick: take });
  const count = () => { const n = files.length - off.size; go.textContent = n ? `Bei ${plural(n, 'Datei', 'Dateien')} übernehmen` : 'Nichts ausgewählt'; go.disabled = !n; };
  const row = (file) => {
    const { category, tags, like } = file.suggested, c = byId('categories', category);
    const node = h('label.planrow', h('input', { type: 'checkbox', checked: true, ariaLabel: `Vorschlag für ${file.name}`, onchange: (e) => { off[e.target.checked ? 'delete' : 'add'](file.id); node.classList.toggle('off', !e.target.checked); count(); } }),
      h('div.planbody', h('div.hintline', typeIcon(file.kind), h('span.cut.grow', { title: file.path }, file.name), h('span.chips', c && h('span.chip', { style: color(c.color) }, lead('category', c), c.name), tags.map((t) => byId('tags', t)).filter(Boolean).map((t) => h('span.chip', { style: color(t.color) }, lead('tag', t), t.name)))),
        h('div.planpath.cut', because(like))));
    return node;
  };
  const veil = h('div.veil', h('div.dialog.wide', { role: 'dialog', ariaLabel: 'Vorschläge durchsehen' }, h('h2', 'Vorschläge durchsehen'),
    h('p', `Gelernt aus ${plural(learned, 'Datei', 'Dateien')}, die schon zugeordnet sind. Das geschieht nur auf diesem Mac. Die Dateien selbst bleiben, wo sie sind.`),
    h('div.plan', files.map(row)), h('div.actions', h('span.soft.grow', more ? 'Weitere Vorschläge folgen, wenn diese erledigt sind.' : ''), h('button.btn', { type: 'button', onclick: close }, 'Abbrechen'), go)));
  function close() { veil.remove(); before?.focus?.({ preventScroll: true }); }
  veil.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); };
  async function take() {
    go.disabled = true;
    // Gleiche Vorschläge gemeinsam zuordnen, das ergibt wenige Schritte zum Rückgängigmachen.
    const groups = new Map();
    for (const f of files.filter((f) => !off.has(f.id))) {
      const key = JSON.stringify([f.suggested.category, f.suggested.tags]);
      groups.set(key, [...(groups.get(key) || []), f.id]);
    }
    try {
      for (const [key, ids] of groups) { const [category, tags] = JSON.parse(key); await act.assign(ids, { add_tags: tags, ...(category ? { category } : {}) }, 'Vorschläge übernommen'); }
      toast(`${plural(files.length - off.size, 'Datei', 'Dateien')} zugeordnet.`);
      close();
    } catch { count(); }
  }
  count();
  document.body.append(veil);
  go.focus();
}
