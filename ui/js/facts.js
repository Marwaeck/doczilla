// Absender, Dokumentdatum, eigene Felder und Verknüpfungen: zeigen, eintragen, auswählen.
import { $, ask, h, icon, isoDay, money, number, plain, plural, quickPick, toast, tool, typeIcon } from './dom.js';
import { api, byId, S } from './store.js';
import * as act from './actions.js';
import { openTab } from './editor.js';

export const FIELD_KINDS = { text: ['Text', 'symbol-field'], date: ['Datum', 'calendar'], number: ['Zahl', 'symbol-field'], money: ['Betrag in Euro', 'credit-card'] };
const ORIGIN = { manual: 'Von dir eingetragen', mail: 'Datum der E-Mail', invoice: 'Rechnungsdatum', text: 'Im Dokument gefunden', name: 'Aus dem Dateinamen', year: 'Im Dateinamen steht nur das Jahr', file: 'Kein Datum gefunden, gezeigt wird das der Datei' };

/** Gespeicherter Wert so, wie man ihn liest */
export function showValue(field, value) {
  if (field.kind === 'date') return isoDay(value);
  if (field.kind === 'money') return money(Math.round(Number(value) * 100), 'EUR');
  return field.kind === 'number' ? Number(value).toLocaleString('de-DE', { maximumFractionDigits: 10 }) : value;
}

// Zeiträume --------------------------------------------------------------------------------------

const two = (n) => String(n).padStart(2, '0');
/** 2025, 03.2025 oder 12.03.2025 als [erster Tag, letzter Tag] */
export function span(text) {
  const m = text.trim().match(/^(?:(?:(\d{1,2})\.)?(\d{1,2})\.)?(\d{4})$/);
  if (!m) return null;
  const [, d, mo, y] = m;
  if (!mo) return [`${y}-01-01`, `${y}-12-31`];
  const end = new Date(y, mo, 0).getDate();
  if (mo < 1 || mo > 12 || (d && (d < 1 || d > end))) return null;
  return [`${y}-${two(mo)}-${two(d || 1)}`, `${y}-${two(mo)}-${two(d || end)}`];
}
function range(text) {
  const [a, b] = text.split(/\s*(?:-|–|bis)\s*/), from = span(a), to = b === undefined ? from : span(b);
  return from && to && from[0] <= to[1] ? [from[0], to[1]] : null;
}
export function rangeText(from, to) {
  const year = (from || to || '').slice(0, 4);
  if (from === `${year}-01-01` && to === `${year}-12-31`) return year;
  if (from?.endsWith('-01-01') && to?.endsWith('-12-31')) return `${year} bis ${to.slice(0, 4)}`;
  if (from && span(`${from.slice(5, 7)}.${year}`)?.join() === [from, to].join()) return `${from.slice(5, 7)}.${year}`;
  return from === to ? isoDay(from) : [from && `ab ${isoDay(from)}`, to && `bis ${isoDay(to)}`].filter(Boolean).join(' ');
}

const again = () => act.setScope(S.query.scope, S.query.id);
export async function filterDay() {
  const { years } = await api('facets');
  const pick = (from, to) => () => { Object.assign(S.query, { day_from: from, day_to: to }); again(); };
  quickPick({ placeholder: 'Jahr wählen oder eingeben, z. B. 03.2025 oder 2023-2025', items: (text) => {
    const typed = range(text), list = years.filter((y) => y.year.includes(text.trim())).map((y) => ({ text: y.year, detail: plural(y.count, 'Dokument', 'Dokumente'), icon: S.query.day_from === `${y.year}-01-01` && S.query.day_to === `${y.year}-12-31` ? 'check' : 'calendar', run: pick(`${y.year}-01-01`, `${y.year}-12-31`) }));
    return typed && !/^\d{4}$/.test(text.trim()) ? [{ text: rangeText(...typed), detail: 'Zeitraum', icon: 'calendar', run: pick(...typed) }] : list;
  } });
}
const matching = (list, text) => { const words = plain(text).split(/\s+/).filter(Boolean); return list.filter((s) => words.every((w) => plain(s.name).includes(w))).slice(0, 200); };
export async function filterSender() {
  const { senders } = await api('facets'), q = S.query;
  const on = (name) => q.senders.some((s) => plain(s) === plain(name));
  quickPick({ placeholder: 'Nach Absender filtern', multi: true, items: (text) => matching(senders, text).sort((a, b) => on(b.name) - on(a.name)).map((s) => ({ text: s.name, detail: number(s.count), on: on(s.name),
    run: () => { q.senders = on(s.name) ? q.senders.filter((x) => plain(x) !== plain(s.name)) : [...q.senders, s.name]; again(); } })) });
}
/** Alles von einem Absender zeigen */
export function showSender(name) {
  $('#search').value = '';
  act.setScope('all', null, { ...act.NO_FILTER, senders: [name], sort: 'day', desc: true });
}

// Eintragen --------------------------------------------------------------------------------------

export async function pickSender(rows) {
  const ids = rows.map((r) => r.id), { senders } = await api('facets');
  const set = (sender, label) => act.assign(ids, { sender }, label);
  quickPick({ placeholder: `Absender für ${ids.length === 1 ? '1 Datei' : `${ids.length} Dateien`} suchen oder eintragen`, createText: 'Eintragen',
    items: (text) => [...matching(senders, text).map((s) => ({ text: s.name, detail: number(s.count), icon: 'organization', run: () => set(s.name, `Absender „${s.name}“`) })),
      { text: 'Automatisch erkennen', icon: 'wand', run: () => set('auto', 'Absender automatisch') }, { text: 'Kein Absender', icon: 'circle-slash', run: () => set(null, 'Absender entfernt') }],
    create: (name) => set(name, `Absender „${name}“`) });
}

export async function editField(entry) {
  const result = await ask({ title: entry ? 'Feld umbenennen' : 'Neues Feld', ok: entry ? 'Umbenennen' : 'Anlegen', name: entry?.name || '', text: entry ? undefined : 'Zum Beispiel Vertragsnummer oder Garantie bis. Die Art lässt sich später nicht mehr ändern.',
    choices: entry ? undefined : Object.entries(FIELD_KINDS).map(([value, [text]]) => [value, text]) });
  return result && api('field_save', { id: entry?.id ?? null, name: result.name, kind: entry?.kind || result.choice });
}
export async function deleteField(entry) {
  const text = entry.count ? `In ${plural(entry.count, 'Datei', 'Dateien')} steht dazu ein Wert. Er wird mit gelöscht und lässt sich nicht zurückholen.` : 'Es ist noch nirgends ausgefüllt.';
  if (await ask({ title: `Feld „${entry.name}“ löschen?`, text, ok: 'Feld löschen', danger: true })) await api('field_delete', { id: entry.id });
}

/** Eingabe direkt in den Eigenschaften. Enter sichert, Escape bricht ab. */
function inline(place, { value, type, label, hint, save }) {
  const input = h('input', { type, value, ariaLabel: label, placeholder: hint });
  let done = false;
  const end = async (keep) => {
    if (done) return;
    done = true;
    // Ohne Fokus zeichnen sich die Eigenschaften nach dem Sichern neu.
    if (keep && input.value !== value) { input.blur(); input.disabled = true; try { return await save(input.value); } catch { input.disabled = false; done = false; return input.focus(); } }
    line.replaceWith(place);
  };
  const line = h('span.inline', input);
  input.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Enter') { e.preventDefault(); end(true); } if (e.key === 'Escape') end(false); };
  input.onblur = () => end(true);
  place.replaceWith(line);
  input.focus(); input.select?.();
}

export function documentBlock(item) {
  const ids = [item.id];
  const day = h('button.value', { title: ORIGIN[item.day_from], onclick: () => inline(day, { value: item.day_from === 'year' ? '' : item.day, type: 'date', label: 'Datum', save: (value) => act.assign(ids, { day: value || null }, value ? `Datum ${isoDay(value)}` : 'Datum automatisch') }) },
    isoDay(item.day), item.day_from === 'file' && h('small.faint', ' Dateidatum'));
  return h('div.prop.facts', h('dl', h('dt', 'Absender'), h('dd', h('button.value' + (item.sender ? '' : '.faint'), { title: 'Absender ändern', onclick: () => pickSender([item]) }, item.sender || 'nicht erkannt'), item.sender && tool('list-filter', `Alles von „${item.sender}“ zeigen`, () => showSender(item.sender))),
    h('dt', 'Datum'), h('dd', day, item.day_from === 'manual' && tool('wand', 'Datum wieder automatisch erkennen', () => act.assign(ids, { day: null }, 'Datum automatisch')))));
}

export function fieldsBlock(item) {
  const root = h('div.prop.facts'), list = h('dl');
  const line = (field) => {
    const value = item.fields[field.id];
    const save = (next) => act.assign([item.id], { fields: { [field.id]: next || null } }, next ? `${field.name} eingetragen` : `${field.name} geleert`);
    const show = h('button.value', { title: `${field.name} ändern`, onclick: () => inline(show, { value: value === undefined ? '' : field.kind === 'money' || field.kind === 'number' ? value.replace('.', ',') : value, type: field.kind === 'date' ? 'date' : 'text', label: field.name, hint: { money: '0,00', number: '0' }[field.kind], save }) }, value === undefined ? 'leer' : showValue(field, value));
    return [h('dt.cut', { title: field.name }, field.name), h('dd', show, value !== undefined && field.kind === 'date' && item.due !== value && tool('bell', 'Als Frist setzen', () => act.assign([item.id], { due: value }, `Frist ${isoDay(value)}`)), value !== undefined && tool('close', `${field.name} leeren`, () => save(null)))];
  };
  const add = () => {
    const start = (field) => { if (!field) return; const parts = line(field); list.append(...parts); if (!list.isConnected) root.querySelector('.soft')?.replaceWith(list); parts[1].firstChild.click(); };
    const open = S.data.fields.filter((f) => !(f.id in item.fields));
    quickPick({ placeholder: 'Welches Feld ausfüllen?', items: [...open.map((f) => ({ text: f.name, detail: FIELD_KINDS[f.kind][0], icon: FIELD_KINDS[f.kind][1], run: () => start(f) })),
      { text: 'Neues Feld anlegen …', icon: 'add', run: async () => { const id = await editField(); if (id) { await new Promise((r) => setTimeout(r, 0)); S.data = await api('state'); start(byId('fields', id)); } } }] });
  };
  const filled = S.data.fields.filter((f) => f.id in item.fields);
  list.append(...filled.flatMap(line));
  root.append(h('h3', 'Felder', tool('add', 'Feld ausfüllen', add)), filled.length ? list : h('span.soft', 'Keine'));
  return root;
}

// Verknüpfen -------------------------------------------------------------------------------------

const openDoc = (d) => openTab({ type: 'file', id: d.id, title: d.name, kind: d.kind, category: d.category });
const docLine = (d, detail, button) => h('div.attline', h('button.node.grow', { title: d.name, style: { 'padding-left': 0 }, onclick: () => openDoc(d) }, typeIcon(d.kind), h('span.cut' + (d.missing ? '.faint' : ''), d.name), h('span.count', detail)), button);

export function linksBlock(item) {
  const ids = [item.id];
  const add = () => quickPick({ placeholder: 'Dokument zum Verknüpfen suchen', items: async (text) => {
    const rows = await api('lookup', { query: { scope: 'all', text, sort: 'modified', desc: true }, limit: 40 });
    return rows.filter((r) => r.id !== item.id && !item.linked.some((l) => l.id === r.id)).map((r) => ({ text: r.name, detail: r.mailbox ? 'Apple Mail' : r.dir, kind: r.kind, run: () => act.assign(ids, { link: [r.id] }, `Mit „${r.name}“ verknüpft`) }));
  } });
  return h('div.prop', h('h3', 'Verknüpft', tool('add', 'Dokument verknüpfen', add)), item.linked.length ? item.linked.map((l) => docLine(l, isoDay(l.day), tool('close', 'Verknüpfung lösen', () => act.assign(ids, { unlink: [l.id] }, 'Verknüpfung gelöst')))) : h('span.soft', 'Keine'));
}

/** Alle ausgewählten Dokumente miteinander verknüpfen */
export async function linkAll(rows) {
  const ids = rows.map((r) => r.id);
  if (ids.length < 2) return toast('Wähle dafür mindestens zwei Dokumente aus.');
  if (ids.length > 30) return toast('Verknüpfen geht mit höchstens 30 Dokumenten auf einmal.', { bad: true });
  await act.assign(ids, { link: ids }, 'Dokumente verknüpft');
  toast(`${plural(ids.length, 'Dokument', 'Dokumente')} miteinander verknüpft.`);
}

/** Ähnliche Dokumente, leer wenn es keine gibt */
export async function similarFor(id) {
  const list = await api('similar', { id }).catch(() => []);
  return list.length ? h('div.prop', h('h3', 'Ähnliche Dokumente'), list.map((d) => docLine(d, isoDay(d.day), tool('link', 'Verknüpfen', () => act.assign([id], { link: [d.id] }, `Mit „${d.name}“ verknüpft`))))) : null;
}
