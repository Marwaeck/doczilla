// Steuerexport: Belege eines Jahres auswählen und als ZIP mit Übersichtstabelle sichern.
import { color, day, h, number, plural, size, toast, typeIcon } from './dom.js';
import { api, byId, S, shell } from './store.js';

const looksLikeReceipt = (name) => /rechnung|beleg|quittung|steuer|spende/i.test(name);

export async function taxExport() {
  const d = S.data, before = document.activeElement, off = new Set();
  const picked = { categories: new Set(d.categories.filter((c) => looksLikeReceipt(c.name)).map((c) => c.id)), tags: new Set(d.tags.filter((t) => looksLikeReceipt(t.name)).map((t) => t.id)) };
  let year = null, files = [], turn = 0;
  const years = h('select', { ariaLabel: 'Jahr', onchange: (e) => { year = Number(e.target.value); load(); } });
  const list = h('div.plan'), sum = h('span.soft.grow'), go = h('button.btn.main', { type: 'button', onclick: save }, 'Als ZIP sichern …');
  const choice = (key, entry) => h('button.chip.pickchip' + (picked[key].has(entry.id) ? '.on' : ''), { type: 'button', ariaPressed: String(picked[key].has(entry.id)), style: color(entry.color),
    onclick: (e) => { const on = !picked[key].delete(entry.id); if (on) picked[key].add(entry.id); e.currentTarget.classList.toggle('on', on); e.currentTarget.ariaPressed = String(on); load(); } },
  h('i', { className: key === 'categories' ? 'rider' : 'dot' }), entry.name);
  const veil = h('div.veil', h('div.dialog.wide', { role: 'dialog', ariaLabel: 'Steuerexport' }, h('h2', 'Steuerexport'),
    h('p', 'DocZilla kopiert die Belege in ein ZIP und legt eine Übersichtstabelle dazu. Deine Originale bleiben unberührt. Eine Jahreszahl im Dateinamen geht vor dem Datum der Datei.'),
    h('div.taxhead', years, h('div.chips', d.categories.map((c) => choice('categories', c)), d.tags.map((t) => choice('tags', t)))),
    list, h('div.actions', sum, h('button.btn', { type: 'button', onclick: close }, 'Abbrechen'), go)));
  function close() { turn++; veil.remove(); before?.focus?.({ preventScroll: true }); }
  veil.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); };

  const chosen = () => files.filter((f) => !off.has(f.id));
  function count() {
    const ready = chosen();
    sum.textContent = ready.length ? `${plural(ready.length, 'Beleg', 'Belege')}, ${size(ready.reduce((n, f) => n + f.size, 0))}` : '';
    go.disabled = !ready.length;
  }
  async function load() {
    const mine = ++turn, ask = (y) => api('tax_plan', { year: y, categories: [...picked.categories], tags: [...picked.tags] });
    let plan = await ask(year);
    // Vorgabe: das letzte abgeschlossene Jahr, sonst das neueste mit Belegen
    if (!plan.years.some((y) => y.year === year)) {
      const last = new Date().getFullYear() - 1;
      year = (plan.years.find((y) => y.year === last) || plan.years[0])?.year ?? null;
      if (year !== null) plan = await ask(year);
    }
    if (mine !== turn) return;
    files = plan.files;
    years.replaceChildren(...plan.years.map((y) => h('option', { value: y.year, selected: y.year === year }, `${y.year} (${number(y.count)})`)));
    years.hidden = !plan.years.length;
    list.replaceChildren(...(files.length ? files.map(row) : [h('div.planempty', picked.categories.size + picked.tags.size ? 'Keine Datei gehört zu dieser Auswahl.' : 'Wähle oben, welche Kategorien und Tags deine Belege haben.')]));
    count();
  }
  function row(f) {
    const node = h('label.planrow' + (off.has(f.id) ? '.off' : ''), h('input', { type: 'checkbox', checked: !off.has(f.id), ariaLabel: f.name, onchange: (e) => { off[e.target.checked ? 'delete' : 'add'](f.id); node.classList.toggle('off', !e.target.checked); count(); } }),
      h('div.planbody', h('div.hintline', typeIcon(f.kind), h('span.cut.grow', { title: f.path }, f.name), h('span.soft.num', day(f.modified)), h('span.soft.num', size(f.size))),
        h('div.planpath.cut', [byId('categories', f.category)?.name, ...f.tags.map((t) => byId('tags', t)?.name)].filter(Boolean).join(', '), f.named ? '' : h('span.faint', '  Jahr aus dem Datum'), f.missing ? '  Datei fehlt' : f.cloud ? '  Liegt nur in iCloud' : '')));
    return node;
  }
  async function save() {
    go.disabled = true;
    try {
      const result = await shell('tax_export', { year, ids: chosen().map((f) => f.id) });
      if (!result) return;
      close();
      toast(`${plural(result.done, 'Beleg', 'Belege')} gesichert: ${result.path}`);
      for (const text of result.skipped.slice(0, 3)) toast(`Nicht dabei: ${text}`, { bad: true });
      if (result.skipped.length > 3) toast(`${result.skipped.length - 3} weitere Belege fehlen. Die Gründe stehen in der Übersicht im ZIP.`, { bad: true });
    } catch { /* Meldung steht schon da */ } finally { count(); }
  }
  document.body.append(veil);
  await load();
  years.focus();
}
