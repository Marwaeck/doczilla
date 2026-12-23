import { debounce, h, icon, KINDS, number, plural, toast, tool, typeIcon } from './dom.js';
import { api, byId, fire, on, S } from './store.js';
import * as act from './actions.js';

const TEXT = [['contains', 'enthält'], ['not_contains', 'enthält nicht'], ['is', 'ist genau'], ['starts', 'beginnt mit'], ['ends', 'endet mit']];
const FIELDS = {
  name: ['Dateiname', TEXT, 'z. B. Rechnung'], content: ['Inhalt', [['contains', 'enthält'], ['not_contains', 'enthält nicht']], 'z. B. Kundennummer 4711'],
  ext: ['Dateiendung', [['is', 'ist'], ['is_not', 'ist nicht']], 'z. B. pdf, docx'], kind: ['Art', [['is', 'ist'], ['is_not', 'ist nicht']]],
  path: ['Speicherort', TEXT, 'z. B. Downloads'], size: ['Größe', [['greater', 'größer als'], ['less', 'kleiner als']], 'MB'],
  from: ['Absender', TEXT, 'z. B. Krankenkasse'], day: ['Dokumentdatum', [['year', 'im Zeitraum'], ['from', 'ab'], ['until', 'bis'], ['within', 'in den letzten'], ['older', 'vor mehr als']], 'z. B. 2025 oder 03.2025'],
  sender: ['Rechnung von', TEXT, 'z. B. Stadtwerke'], amount: ['Rechnungsbetrag', [['greater', 'größer als'], ['less', 'kleiner als']], '100'],
  modified: ['Geändert', [['within', 'in den letzten'], ['older', 'vor mehr als']], 'Tage'], created: ['Erstellt', [['within', 'in den letzten'], ['older', 'vor mehr als']], 'Tage'],
};
const FILLED = [['set', 'ist ausgefüllt'], ['unset', 'ist leer']], NUMBER = [['greater', 'größer als'], ['less', 'kleiner als'], ['is', 'ist genau']];
const OWN = { text: [[...TEXT, ...FILLED], 'Wert'], number: [[...NUMBER, ...FILLED], '0'], money: [[...NUMBER, ...FILLED], '100'],
  date: [[['soon', 'in den nächsten'], ['past', 'liegt zurück'], ['year', 'im Zeitraum'], ['from', 'ab'], ['until', 'bis'], ...FILLED], 'z. B. 2027 oder 31.12.2027'] };
const DAYS = ['within', 'older', 'soon'], EMPTY = ['set', 'unset', 'past'];
/** Feste Eigenschaften und eigene Felder: Schlüssel -> [Name, Vergleiche, Hinweis] */
const known = () => ({ ...FIELDS, ...Object.fromEntries(S.data.fields.map((f) => [`field:${f.id}`, [f.name, ...OWN[f.kind]]])) });
const ACTIONS = { category: ['Kategorie setzen', 'categories'], tag: ['Tag vergeben', 'tags'], folder: ['In Ordner zeigen', 'folders'], favorite: ['Als Favorit markieren'], archive: ['Zur Ablage vorschlagen'] };

const options = (list, value) => list.map(([v, text]) => h('option', { value: v, selected: v === value }, text));

export function ruleView(tab, change, close) {
  const stored = S.data.rules.find((r) => r.id === tab.id);
  const seed = tab.seed;
  const rule = stored ? structuredClone(stored) : { id: 0, name: seed ? `Wie „${seed.name}“` : '', enabled: true, any: false,
    conditions: seed ? [{ field: 'name', op: 'contains', value: seed.name.replace(/\.[^.]+$/, '').split(/[\s_\-.]+/).find((w) => w.length > 3 && !/\d/.test(w)) || seed.name }, { field: 'ext', op: 'is', value: seed.ext }] : [{ field: 'name', op: 'contains', value: '' }],
    actions: [{ kind: 'category', target: null }] };
  delete rule.count;
  const conditions = h('div'), actions = h('div'), matches = h('div.matches'), info = h('span.soft');
  const touched = () => { if (!tab.dirty) change({ dirty: true }); preview(); };

  const drawConditions = () => conditions.replaceChildren(...rule.conditions.map((c, i) => {
    const all = known(), gone = !all[c.field], [, ops, hint] = all[c.field] || ['', [[c.op, 'gibt es nicht mehr']], ''];
    const value = EMPTY.includes(c.op) || gone ? h('span.grow') : c.field === 'kind' ? h('select', { onchange: (e) => { c.value = e.target.value; touched(); } }, options([['', 'Bitte wählen'], ...Object.entries(KINDS).map(([k, [t]]) => [k, t])], c.value))
      : h('input', { type: 'text', value: c.value, placeholder: DAYS.includes(c.op) ? 'Tage' : hint, ariaLabel: 'Wert', oninput: (e) => { c.value = e.target.value; touched(); } });
    const unit = EMPTY.includes(c.op) || gone ? null : DAYS.includes(c.op) ? 'Tagen' : { size: 'MB', amount: 'Euro' }[c.field] || (byId('fields', Number(c.field.split(':')[1]))?.kind === 'money' ? 'Euro' : null);
    return h('div.line', h('select', { ariaLabel: 'Eigenschaft', onchange: (e) => { c.field = e.target.value; c.op = known()[c.field][1][0][0]; c.value = ''; drawConditions(); touched(); } }, options([...Object.entries(all).map(([k, [t]]) => [k, t]), ...(gone ? [[c.field, 'Gelöschtes Feld']] : [])], c.field)),
      h('select', { ariaLabel: 'Vergleich', onchange: (e) => { c.op = e.target.value; drawConditions(); touched(); } }, options(ops, c.op)), value, unit && h('span.soft', unit), tool('trash', 'Bedingung entfernen', () => { rule.conditions.splice(i, 1); drawConditions(); touched(); }));
  }));

  const drawActions = () => actions.replaceChildren(...rule.actions.map((a, i) => {
    const source = ACTIONS[a.kind][1];
    const target = source && h('select', { ariaLabel: 'Ziel', style: { flex: 1 }, onchange: async (e) => {
      if (e.target.value === 'new') { const id = a.kind === 'folder' ? await act.editFolder() : await act.editLabel(a.kind); if (id) a.target = id; } else a.target = Number(e.target.value) || null;
      drawActions(); touched();
    } }, options([['', 'Bitte wählen'], ...S.data[source].map((t) => [String(t.id), a.kind === 'folder' ? act.folderPath(t).join(' / ') : t.name]), ['new', 'Neu anlegen …']], a.target ? String(a.target) : ''));
    return h('div.line', h('select', { ariaLabel: 'Aktion', onchange: (e) => { a.kind = e.target.value; a.target = null; drawActions(); touched(); } }, options(Object.entries(ACTIONS).map(([k, [t]]) => [k, t]), a.kind)), target || h('span.grow.soft', a.kind === 'archive' ? (S.data.archive ? 'Bewegt wird erst nach deiner Bestätigung.' : 'Dafür muss die zentrale Ablage eingeschaltet sein.') : ''), tool('trash', 'Aktion entfernen', () => { rule.actions.splice(i, 1); drawActions(); touched(); }));
  }));

  const preview = debounce(async () => {
    const result = await api('rule_preview', { rule: { ...rule, name: rule.name || 'Vorschau' } }).catch(() => null);
    if (!result) return;
    info.textContent = result.total ? `Trifft auf ${plural(result.total, 'Datei', 'Dateien')} zu` : 'Trifft auf keine Datei zu';
    matches.hidden = !result.total;
    matches.replaceChildren(...result.rows.map((r) => h('div', typeIcon(r.kind), h('span.cut', r.name), h('small.cut.soft.grow', r.dir))), result.total > result.rows.length ? h('div.soft', `und ${number(result.total - result.rows.length)} weitere`) : '');
  }, 250);

  const save = async () => {
    if (!rule.name.trim()) { name.focus(); return toast('Gib der Regel einen Namen.', { bad: true }); }
    const id = await api('rule_save', { rule });
    rule.id = id;
    change({ dirty: false, id, title: rule.name, seed: null });
    toast(rule.enabled ? 'Regel gespeichert und angewendet.' : 'Regel gespeichert, aber angehalten.');
  };
  const name = h('input.title', { type: 'text', value: rule.name, placeholder: 'Name der Regel', ariaLabel: 'Name der Regel', oninput: (e) => { rule.name = e.target.value; touched(); } });
  const node = h('div.view', { onkeydown: (e) => { if ((e.metaKey || e.ctrlKey) && e.key === 's') { e.preventDefault(); save(); } } }, h('div.scroll', h('div.form', name,
    h('h2', 'Wenn'), h('div.line', h('select', { onchange: (e) => { rule.any = e.target.value === 'any'; touched(); } }, options([['all', 'alle Bedingungen zutreffen'], ['any', 'mindestens eine Bedingung zutrifft']], rule.any ? 'any' : 'all'))),
    conditions, h('button.btn', { onclick: () => { rule.conditions.push({ field: 'name', op: 'contains', value: '' }); drawConditions(); touched(); } }, icon('add'), 'Bedingung'),
    h('h2', 'Dann'), actions, h('button.btn', { onclick: () => { rule.actions.push({ kind: 'tag', target: null }); drawActions(); touched(); } }, icon('add'), 'Aktion'),
    h('p.note', 'Regeln ordnen nur innerhalb von DocZilla zu. Sie verschieben, benennen und ändern nie eine Datei. Was du von Hand festlegst, geht vor.'),
    h('div', { style: { display: 'flex', gap: '8px', margin: '22px 0' } }, h('button.btn.main', { onclick: save }, 'Regel speichern'),
      h('label.line', { style: { margin: '0 0 0 8px' } }, h('input', { type: 'checkbox', checked: rule.enabled, onchange: (e) => { rule.enabled = e.target.checked; touched(); } }), 'Eingeschaltet'), h('span.grow'),
      h('button.btn.danger', { onclick: async () => { if (rule.id) await api('rule_delete', { id: rule.id }); close(); } }, rule.id ? 'Regel löschen' : 'Verwerfen')),
    h('div.line', info), matches)));
  drawConditions(); drawActions(); preview();
  return { node };
}
