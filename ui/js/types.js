// Dateitypen abwählen: ganze Arten oder einzelne Endungen.
import { h, KINDS, number, plural, toast, typeIcon } from './dom.js';
import { openTab } from './editor.js';
import { api, fire, on } from './store.js';

let types = null;
const load = async () => { types = await api('types'); fire('types'); };

async function set(what, enabled) {
  await api('type_set', { kind: null, ext: null, ...what, on: enabled });
  await load();
}

/** Öffnet die Einstellungen beim Abschnitt Dateitypen. */
export async function openTypes() {
  document.querySelector('.quick')?.remove();
  openTab({ type: 'settings' });
  await load();
  document.querySelector('#dateitypen')?.scrollIntoView({ block: 'start' });
}

/** Aus dem Kontextmenü einer Datei: alle mit dieser Endung ausblenden. */
export async function hideExt(ext) {
  await set({ ext }, false);
  toast(`${ext ? `.${ext}-Dateien sind` : 'Dateien ohne Endung sind'} abgewählt. Du findest sie in den Einstellungen unter „Dateitypen“.`, { action: 'Rückgängig', run: () => set({ ext }, true) });
}

export function typeSettings() {
  if (!types) return [];
  const ending = (kind, e) => h('button.filter' + (e.on && kind.on ? '.on' : ''), { ariaPressed: String(e.on), disabled: !kind.on, title: e.on ? 'Abwählen' : 'Wieder anwählen', onclick: () => set({ ext: e.ext }, !e.on) },
    e.ext ? `.${e.ext}` : 'ohne Endung', h('span.num.soft', number(e.count)));
  return [h('h2', { id: 'dateitypen' }, 'Dateitypen'),
    h('p.soft', { style: { 'max-width': '65ch', margin: '0 0 6px' } }, 'Abgewählte Typen erscheinen nirgends in DocZilla, auch nicht in der Suche und auf dem iPhone. Die Dateien bleiben, wo sie sind. Tags, Kategorien und Notizen sind wieder da, sobald du den Typ anwählst.'),
    ...types.map((t) => h('div.typerow' + (t.on ? '' : '.off'),
      h('label', h('input', { type: 'checkbox', checked: t.on, onchange: (e) => set({ kind: t.kind }, e.target.checked) }), typeIcon(t.kind), h('strong', KINDS[t.kind][0]), h('span.soft', t.count ? plural(t.count, 'Datei', 'Dateien') : 'keine Dateien')),
      t.kind === 'mail' ? h('p.soft', 'Gilt auch für Nachrichten aus Apple Mail und ihre Anhänge.') : null,
      t.exts.length > 1 || t.exts.some((e) => !e.on) ? h('div.endings', t.exts.map((e) => ending(t, e))) : null))];
}

/** Lädt die Liste und hält sie aktuell, solange die Einstellungen offen sind. */
export function watchTypes(shown, draw) {
  load();
  on('types', () => shown() && draw());
  let timer;
  on('data', () => { clearTimeout(timer); if (shown()) timer = setTimeout(load, 400); });
}
