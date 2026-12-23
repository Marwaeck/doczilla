// Zentrale Ablage: einrichten, Vorschau prüfen, ablegen, zurücklegen. Ohne eingerichteten Ordner ist sie aus.
import { ask, h, icon, moment, plural, toast } from './dom.js';
import { api, fire, layout, S, saveLayout, shell } from './store.js';

export async function setupArchive() {
  const result = await ask({ title: 'Zentrale Ablage einschalten', name: S.data.archive || S.data.archive_default, ok: 'Einschalten',
    text: 'DocZilla legt diesen Ordner an, falls er fehlt. Dateien kommen nur hinein, wenn du sie auswählst und die Vorschau bestätigst. Nimm den Ordner in deine Datensicherung auf, zum Beispiel in Time Machine.' });
  if (!result) return false;
  await api('filing_setup', { path: result.name });
  toast('Die zentrale Ablage ist eingeschaltet.');
  return true;
}
export async function chooseArchive() { if (await shell('choose_archive')) toast('Der Ablageordner ist festgelegt.'); }
export async function archiveOff() {
  if (await ask({ title: 'Zentrale Ablage ausschalten?', text: 'Der Ordner und alle Dateien darin bleiben, wo sie sind. Über den Verlauf kannst du Dateien weiterhin zurücklegen.', ok: 'Ausschalten' })) await api('filing_off');
}
export function showHistory() { Object.assign(layout, { panel: true, panelTab: 'moves' }); saveLayout(); fire('layout'); }

const short = (path) => (S.data.archive && path.startsWith(`${S.data.archive}/`) ? path.slice(S.data.archive.length + 1) : path);
const parent = (path) => path.slice(0, path.lastIndexOf('/'));

/** Meldet das Ergebnis. Was nicht ging, bleibt mit Grund stehen. */
function report(outcomes, done) {
  const good = outcomes.filter((o) => o.ok), bad = outcomes.filter((o) => !o.ok);
  if (good.length) toast(`${plural(good.length, 'Datei', 'Dateien')} ${done}.`, { action: 'Verlauf', run: showHistory });
  for (const note of new Set(good.map((o) => o.note).filter(Boolean))) toast(note);
  for (const o of bad.slice(0, 3)) toast(`${o.from.split('/').pop()}: ${o.note}`, { bad: true });
  if (bad.length > 3) toast(`${bad.length - 3} weitere Dateien blieben liegen. Die Gründe stehen im Verlauf.`, { bad: true });
}

export async function fileAway(rows) {
  if (!rows.length) return;
  if (!S.data.archive) return;
  const before = document.activeElement;
  // Bei E-Mails aus Apple Mail stehen hier ihre Anhänge.
  const entries = await api('filing_entries', { ids: rows.map((r) => r.id) });
  return review(entries, before);
}
/** Legt einen einzelnen E-Mail-Anhang ab. */
export const fileAttachment = (id, part) => review([{ id, part }], document.activeElement);

async function review(entries, before) {
  let plan = [], turn = 0;
  const alias = h('input', { type: 'checkbox', onchange: () => { for (const e of entries) e.alias = alias.checked; load(); } });
  const aliasLine = h('label.aliasline', alias, 'Am alten Ort einen Alias hinterlassen');
  const list = h('div.plan'), go = h('button.btn.main', { type: 'button', onclick: run }, 'Verschieben'), sum = h('span.soft.grow');
  const veil = h('div.veil', h('div.dialog.wide', { role: 'dialog', ariaLabel: 'In die Ablage legen' }, h('h2', 'In die Ablage legen'),
    h('p', 'Prüfe, wohin die Originale kommen. Erst der Knopf unten bewegt etwas. Über den Verlauf kannst du alles zurücklegen.'), h('datalist', { id: 'planfolders' }, [...S.data.categories.map((c) => c.name), 'Ohne Kategorie'].map((value) => h('option', { value }))),
    list, aliasLine, h('div.actions', sum, h('button.btn', { type: 'button', onclick: close }, 'Abbrechen'), go)));
  function close() { turn++; veil.remove(); before?.focus?.({ preventScroll: true }); }
  veil.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); };

  async function load() {
    const mine = ++turn;
    go.disabled = true;
    let next;
    try { next = await api('filing_plan', { entries }); } catch { if (!plan.length) close(); return; }
    if (mine !== turn) return;
    plan = next;
    // Den Eingabefokus über das Neuzeichnen retten
    const at = document.activeElement?.dataset?.at;
    list.replaceChildren(...plan.map(line));
    if (at) list.querySelector(`[data-at="${at}"]`)?.focus();
    const ready = plan.filter((p) => !p.blocked && !p.skip), copies = ready.filter((p) => p.copy).length, moves = ready.length - copies;
    const parts = [moves && plural(moves, 'Original verschieben', 'Originale verschieben'), copies && (moves ? `${copies} kopieren` : plural(copies, 'Datei kopieren', 'Dateien kopieren'))].filter(Boolean);
    go.textContent = parts.join(', ') || 'Nichts ausgewählt';
    go.disabled = !ready.length;
    aliasLine.hidden = !ready.some((p) => !p.copy);
    const blocked = plan.filter((p) => p.blocked).length;
    sum.textContent = blocked ? `${plural(blocked, 'Datei bleibt', 'Dateien bleiben')} liegen` : '';
  }
  function line(p, i) {
    const e = entries[i], off = p.blocked || p.skip;
    const set = (key) => (event) => { e[key] = key === 'year' ? Number(event.target.value) : event.target.value; load(); };
    const box = (key, value, label, extra) => h('input', { type: 'text', value, ariaLabel: label, 'data-at': `${key}${i}`, onchange: set(key), onkeydown: (k) => { if (k.key === 'Enter') k.target.blur(); }, disabled: p.skip, ...extra });
    return h('div.planrow' + (off ? '.off' : ''), h('input', { type: 'checkbox', checked: !p.skip, disabled: Boolean(p.blocked), 'data-at': `skip${i}`, ariaLabel: `${p.name} ablegen`, onchange: (c) => { e.skip = !c.target.checked; load(); } }),
      h('div.planbody',
        h('div.planfields', box('folder', p.folder, 'Ordner', { list: 'planfolders' }), h('span.faint', '/'), box('year', String(p.year), 'Jahr', { className: 'year num', inputMode: 'numeric' }), h('span.faint', '/'), box('name', p.name, 'Dateiname', { className: 'grow' }),
          h('select', { ariaLabel: 'Art', 'data-at': `copy${i}`, disabled: Boolean(p.copy_only) || p.skip, onchange: (c) => { e.copy = c.target.value === 'copy'; load(); } }, h('option', { value: 'move', selected: !p.copy }, 'Verschieben'), h('option', { value: 'copy', selected: p.copy }, 'Kopieren'))),
        h('div.planpath.cut', { title: p.from }, h('span.faint', p.part === null ? 'Von ' : 'Aus E-Mail '), p.part === null ? parent(p.from) : p.mail),
        !p.blocked && !p.skip && h('div.planpath.cut', { title: p.to }, h('span.faint', 'Nach '), short(p.to)),
        p.blocked ? h('div.planhint.stop', icon('error'), p.blocked) : [p.copy_only && h('div.planhint', icon('info'), p.copy_only), p.twin && h('div.planhint', { title: p.twin }, icon('warning'), `Derselbe Inhalt liegt schon in der Ablage: ${short(p.twin)}`), p.across && !p.skip && h('div.planhint', icon('info'), 'Die Ablage liegt auf einem anderen Laufwerk. DocZilla kopiert und prüft die Datei, das Original kommt danach in den Papierkorb.'), p.renamed && !p.skip && h('div.planhint', icon('warning'), 'Der Name ist dort schon vergeben, deshalb der Zusatz in Klammern.')]));
  }
  async function run() {
    go.disabled = true;
    const chosen = plan.filter((p) => !p.blocked && !p.skip);
    try { report(await api('filing_run', { entries: chosen }), 'abgelegt'); close(); S.selection.clear(); fire('selection'); } catch { load(); }
  }
  document.body.append(veil);
  await load();
  list.querySelector('input')?.focus();
}

const STATES = { geplant: 'Ungeklärt, das Laufwerk war nicht erreichbar', erledigt: '', gescheitert: 'Nicht verschoben', 'rückwärts': 'Ungeklärt, das Laufwerk war nicht erreichbar', 'zurück': 'Zurückgelegt' };
/** Inhalt des Reiters „Verlauf“ im unteren Bereich */
export async function historyView() {
  const batches = await api('filing_history');
  if (!batches.length) return [h('div.good', 'Noch keine Datei verschoben. Hier steht später jede Ablage, und du kannst sie zurücklegen.')];
  const back = async (event, moves, many) => {
    if (many && !(await ask({ title: `${plural(moves.length, 'Datei', 'Dateien')} zurücklegen?`, text: 'Jede Datei kommt an ihren alten Ort zurück. Liegt dort inzwischen etwas anderes, bleibt sie in der Ablage.', ok: 'Zurücklegen' }))) return;
    event.target.disabled = true;
    try { report(await api('filing_return', { moves: moves.map((m) => m.id) }), 'zurückgelegt'); } finally { fire('panel'); }
  };
  return batches.map((b) => {
    const open = b.moves.filter((m) => m.state === 'erledigt' && !m.copy);
    return h('div.batch', h('div.batchhead', h('strong', b.label), h('span.soft.num', moment(b.at)), h('span.soft', plural(b.moves.length, 'Datei', 'Dateien')), h('span.grow'), open.length > 1 && h('button.btn', { onclick: (e) => back(e, open, true) }, 'Alle zurücklegen')),
      b.moves.map((m) => h('div.moved', icon(m.state === 'gescheitert' ? 'error' : m.state === 'zurück' ? 'discard' : m.copy ? 'copy' : 'check'), h('div.grow', h('div.cut', { title: m.to }, m.to.split('/').pop(), h('span.soft', `  ${[m.copy && m.state === 'erledigt' ? 'Kopie' : STATES[m.state], m.note].filter(Boolean).join('. ')}`)),
        h('div.planpath.cut', { title: `${m.from}\n${m.to}` }, `${m.part === null ? parent(m.from) : 'Aus einer E-Mail'}  →  ${short(parent(m.to))}`)), m.state === 'erledigt' && !m.copy && h('button.btn', { onclick: (e) => back(e, [m]) }, 'Zurücklegen'))));
  });
}
