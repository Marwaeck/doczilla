import { $, h, icon, moment, plural, tool } from './dom.js';
import { api, layout, on, S, saveLayout, fire } from './store.js';
import * as act from './actions.js';
import { openTab } from './editor.js';
import { historyView } from './filing.js';

export async function drawPanel() {
  if (!layout.panel) return;
  const show = (tab) => { layout.panelTab = tab; saveLayout(); drawPanel(); };
  const tab = (id, name, count) => h('button.ptab' + (layout.panelTab === id ? '.on' : ''), { onclick: () => show(id) }, name, count ? h('span.soft.num', count) : null);
  const body = h('div.scroll');
  $('#panel').replaceChildren(h('div.panelhead', tab('problems', 'Prüfung', S.report?.problems.length), tab('log', 'Protokoll'), tab('moves', 'Verlauf'), h('span.grow'),
    layout.panelTab === 'problems' && tool('refresh', 'Erneut prüfen', () => act.validate()), tool('close', 'Bereich schließen', () => { layout.panel = false; saveLayout(); fire('layout'); })), body);
  if (layout.panelTab === 'moves') return body.replaceChildren(...await historyView());
  if (layout.panelTab === 'log') {
    const list = await api('log');
    return body.replaceChildren(...(list.length ? list.map((l) => h('div.logline', h('time.num', moment(l.at)), h('span', l.text))) : [h('div.good', 'Noch keine Einträge')]));
  }
  if (S.checking) return body.replaceChildren(h('div.good', icon('loading'), S.progress ? ` ${S.progress.what}: ${S.progress.done} von ${S.progress.total}` : ' Datenbank wird geprüft …'));
  const r = S.report;
  if (!r) return body.replaceChildren(h('div.good', h('p', 'Die Prüfung vergleicht die Datenbank mit deiner Festplatte. Deine Dateien werden dabei nur gelesen.'), h('button.btn.main', { onclick: () => act.validate() }, 'Datenbank prüfen')));
  const checked = h('p.note', { style: { margin: '6px 0 0' } }, `Geprüft am ${moment(r.at)}: ${r.checked.join(', ')}`);
  if (!r.problems.length) return body.replaceChildren(h('div.good', icon('pass'), ' Die Datenbank ist in Ordnung.', checked));
  body.replaceChildren(...r.problems.map((p) => h('div.problem', icon({ error: 'error', warning: 'warning', info: 'info' }[p.level]), h('div', h('strong', p.title), h('div.soft', p.detail)),
    p.rule ? h('button.btn', { onclick: () => openTab({ type: 'rule', id: p.rule }) }, 'Regel öffnen') : p.fix ? h('button.btn', { onclick: async (e) => { e.currentTarget.disabled = true; try { await api('repair', { code: p.code, ids: p.files.map((f) => f[0]) }); } finally { act.validate(); } } }, p.fix) : h('span'),
    p.files.length ? h('details.more', h('summary.soft', plural(p.files.length, 'Datei zeigen', 'Dateien zeigen')), h('div.paths', p.files.slice(0, 500).map((f) => h('div', f[1])))) : null)), h('div.good', checked));
}
on('panel', drawPanel);
on('layout', drawPanel);
on('data', () => { if (layout.panel && ['log', 'moves'].includes(layout.panelTab)) drawPanel(); });
