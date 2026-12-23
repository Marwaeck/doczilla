// Steuerjahr: Belege auswählen und als Übersicht (PDF) oder mit allen Dateien (ZIP) sichern.
import { color, day, h, icon, isoDay, money, number, plural, toast, typeIcon } from './dom.js';
import { api, byId, S, shell } from './store.js';

const looksLikeReceipt = (name) => /rechnung|beleg|quittung|steuer|spende/i.test(name);

export async function taxExport() {
  const d = S.data, before = document.activeElement, off = new Set(), seen = new Set();
  const picked = { categories: new Set(d.categories.filter((c) => looksLikeReceipt(c.name)).map((c) => c.id)), tags: new Set(d.tags.filter((t) => looksLikeReceipt(t.name)).map((t) => t.id)) };
  let invoices = true;
  let year = null, files = [], turn = 0;
  const years = h('select', { ariaLabel: 'Jahr', onchange: (e) => { year = Number(e.target.value); load(); } });
  const list = h('div.plan'), sum = h('span.soft.grow'), zip = h('button.btn', { type: 'button', onclick: () => save('tax_export') }, 'Belege als ZIP …'), pdf = h('button.btn.main', { type: 'button', onclick: () => save('tax_pdf') }, 'Übersicht als PDF …');
  const every = h('button.chip.pickchip.on', { type: 'button', ariaPressed: 'true', onclick: () => { invoices = !invoices; every.classList.toggle('on', invoices); every.ariaPressed = String(invoices); load(); } }, 'Alle erkannten Rechnungen');
  const choice = (key, entry) => h('button.chip.pickchip' + (picked[key].has(entry.id) ? '.on' : ''), { type: 'button', ariaPressed: String(picked[key].has(entry.id)), style: color(entry.color),
    onclick: (e) => { const on = !picked[key].delete(entry.id); if (on) picked[key].add(entry.id); e.currentTarget.classList.toggle('on', on); e.currentTarget.ariaPressed = String(on); load(); } },
  h('i', { className: key === 'categories' ? 'rider' : 'dot' }), entry.name);
  const veil = h('div.veil', h('div.dialog.wide', { role: 'dialog', ariaLabel: 'Steuerjahr auswerten' }, h('h2', 'Steuerjahr auswerten'),
    h('p', 'Die Übersicht zeigt alle Belege mit Absender, Datum und Betrag als PDF. Das ZIP enthält zusätzlich Kopien der Dateien und eine Tabelle. Beträge sind automatisch ausgelesen, bitte prüfe sie. Korrigieren kannst du sie in den Eigenschaften der Datei.'),
    h('div.taxhead', years, h('div.chips', every, d.categories.map((c) => choice('categories', c)), d.tags.map((t) => choice('tags', t)))),
    list, h('div.actions', sum, h('button.btn', { type: 'button', onclick: close }, 'Abbrechen'), zip, pdf)));
  function close() { turn++; veil.remove(); before?.focus?.({ preventScroll: true }); }
  veil.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') close(); };

  const chosen = () => files.filter((f) => !off.has(f.id));
  function count() {
    const ready = chosen();
    const totals = {}, open = ready.filter((f) => f.invoice?.cents == null).length;
    for (const f of ready) if (f.invoice?.cents != null) totals[f.invoice.currency || ''] = (totals[f.invoice.currency || ''] || 0) + f.invoice.cents;
    sum.textContent = ready.length ? [plural(ready.length, 'Beleg', 'Belege'), ...Object.entries(totals).map(([currency, cents]) => money(cents, currency)), open ? `${number(open)} ohne Betrag` : ''].filter(Boolean).join(', ') : '';
    zip.disabled = pdf.disabled = !ready.length;
  }
  async function load() {
    const mine = ++turn, ask = (y) => api('tax_plan', { year: y, categories: [...picked.categories], tags: [...picked.tags], invoices });
    let plan = await ask(year);
    // Vorgabe: das letzte abgeschlossene Jahr, sonst das neueste mit Belegen
    if (!plan.years.some((y) => y.year === year)) {
      const last = new Date().getFullYear() - 1;
      year = (plan.years.find((y) => y.year === last) || plan.years[0])?.year ?? null;
      if (year !== null) plan = await ask(year);
    }
    if (mine !== turn) return;
    files = plan.files;
    // Dieselbe Rechnung zweimal: einmal abwählen, danach entscheidet der Nutzer.
    for (const f of files) if (f.twin && !seen.has(f.id)) { seen.add(f.id); off.add(f.id); }
    years.replaceChildren(...plan.years.map((y) => h('option', { value: y.year, selected: y.year === year }, `${y.year} (${number(y.count)})`)));
    years.hidden = !plan.years.length;
    list.replaceChildren(...(files.length ? files.map(row) : [h('div.planempty', invoices || picked.categories.size + picked.tags.size ? 'Zu dieser Auswahl gibt es keine Belege.' : 'Wähle oben, welche Kategorien und Tags deine Belege haben.')]));
    count();
  }
  function row(f) {
    const node = h('label.planrow' + (off.has(f.id) ? '.off' : ''), h('input', { type: 'checkbox', checked: !off.has(f.id), ariaLabel: f.name, onchange: (e) => { off[e.target.checked ? 'delete' : 'add'](f.id); node.classList.toggle('off', !e.target.checked); count(); } }),
      h('div.planbody', h('div.hintline', typeIcon(f.kind), h('span.cut.grow', { title: f.path }, f.name), h('span.soft.num', f.invoice?.date ? isoDay(f.invoice.date) : day(f.modified)), h('span.num.taxsum', f.invoice?.cents == null ? h('span.faint', 'kein Betrag') : money(f.invoice.cents, f.invoice.currency))),
        h('div.planpath.cut', [f.invoice?.sender, f.invoice?.number && `Nr. ${f.invoice.number}`, byId('categories', f.category)?.name, ...f.tags.map((t) => byId('tags', t)?.name)].filter(Boolean).join(', '), f.year_from === 'file' ? h('span.faint', f.kind === 'mail' ? '  Jahr aus dem Datum der E-Mail' : '  Jahr aus dem Dateidatum') : '', f.missing ? '  Datei fehlt' : f.cloud ? '  Liegt nur in iCloud' : ''), f.twin && h('div.planhint', icon('warning'), `Dieselbe Rechnung wie „${f.twin}“`)));
    return node;
  }
  async function save(what) {
    zip.disabled = pdf.disabled = true;
    try {
      const result = await shell(what, { year, ids: chosen().map((f) => f.id) });
      if (!result) return;
      close();
      toast(what === 'tax_pdf' ? `Übersicht gesichert: ${result.path}` : `${plural(result.done, 'Beleg', 'Belege')} gesichert: ${result.path}`);
      for (const text of (result.skipped || []).slice(0, 3)) toast(`Nicht dabei: ${text}`, { bad: true });
      if (result.skipped?.length > 3) toast(`${result.skipped.length - 3} weitere Belege fehlen. Die Gründe stehen in der Übersicht im ZIP.`, { bad: true });
    } catch { /* Meldung steht schon da */ } finally { count(); }
  }
  document.body.append(veil);
  await load();
  years.focus();
}
