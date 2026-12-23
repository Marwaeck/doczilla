// Kleine Helfer für die Oberfläche: Elemente, Formate, Menüs, Auswahl, Dialoge.

/** h('div.klasse', {onclick, title}, kind, ...) baut Elemente. Text wird nie als HTML gelesen. */
export function h(tag, ...rest) {
  const [name, ...classes] = tag.split('.');
  const node = document.createElement(name || 'div');
  if (classes.length) node.className = classes.join(' ');
  const first = rest[0];
  if (first && typeof first === 'object' && !(first instanceof Node) && !Array.isArray(first)) {
    rest.shift();
    for (const [key, value] of Object.entries(first)) {
      if (value === undefined || value === null || value === false) continue;
      if (key === 'style' && typeof value === 'object') for (const [k, v] of Object.entries(value)) node.style.setProperty(k, v);
      else if (key.startsWith('on')) node[key] = value;
      else if (key in node && key !== 'list') node[key] = value;
      else node.setAttribute(key, value === true ? '' : value);
    }
  }
  node.append(...rest.flat(3).filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}
export const $ = (selector) => document.querySelector(selector);
export const icon = (name, extra = '') => h('i', { className: `codicon codicon-${name} ${extra}`, ariaHidden: 'true' });
export const tool = (name, title, onclick, on) => h('button.tool' + (on ? '.on' : ''), { title, ariaLabel: title, onclick }, icon(name));
export const color = (name) => (name ? { '--c': `var(--${name})` } : {});

export const KINDS = { pdf: ['PDF', 'file-pdf'], mail: ['E-Mail', 'mail'], text: ['Text', 'file-text'], table: ['Tabelle', 'table'], slides: ['Präsentation', 'preview'],
  image: ['Bild', 'file-media'], video: ['Video', 'device-camera-video'], audio: ['Audio', 'unmute'], archive: ['Archiv', 'file-zip'], code: ['Code', 'file-code'], other: ['Sonstiges', 'file'] };
export const typeIcon = (kind) => icon((KINDS[kind] || KINDS.other)[1], `type k-${kind}`);
export const COLORS = ['moss', 'teal', 'blue', 'violet', 'berry', 'red', 'orange', 'gold', 'gray'];

export const number = (n) => n.toLocaleString('de-DE');
/** Cent -> 1.234,56 € */
export const money = (cents, currency) => `${(cents / 100).toLocaleString('de-DE', { minimumFractionDigits: 2, maximumFractionDigits: 2 })} ${currency === 'EUR' ? '€' : currency || ''}`.trim();
export const isoDay = (iso) => (iso ? iso.split('-').reverse().join('.') : '');
export const plural = (n, one, many) => `${number(n)} ${n === 1 ? one : many}`;
export function size(bytes) {
  if (!bytes) return '–';
  const units = ['Byte', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (bytes >= 1000 && i < 4) { bytes /= 1000; i++; }
  return `${bytes.toLocaleString('de-DE', { maximumFractionDigits: bytes < 10 && i ? 1 : 0 })} ${units[i]}`;
}
export function day(ms) {
  if (!ms) return '–';
  const date = new Date(ms), today = new Date();
  const days = Math.round((new Date(today).setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 864e5);
  if (days === 0) return `Heute ${date.toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })}`;
  if (days === 1) return 'Gestern';
  return date.toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' });
}
export const moment = (ms) => (ms ? new Date(ms).toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' }) : '–');
export function dueText(due) {
  const [y, m, d] = due.split('-').map(Number);
  const left = Math.round((new Date(y, m - 1, d) - new Date().setHours(0, 0, 0, 0)) / 864e5);
  if (left < 0) return `seit ${plural(-left, 'Tag', 'Tagen')} überfällig`;
  return left === 0 ? 'heute fällig' : left === 1 ? 'morgen fällig' : `in ${left} Tagen fällig`;
}
export function debounce(work, wait) {
  let timer;
  return (...args) => { clearTimeout(timer); timer = setTimeout(() => work(...args), wait); };
}

export function toast(text, { bad, action, run } = {}) {
  const node = h('div.toast' + (bad ? '.bad' : ''), h('span', { style: { 'user-select': 'text', '-webkit-user-select': 'text' } }, text), action && h('button.linkish', { onclick: () => { node.remove(); run(); } }, action));
  $('#toasts').append(node);
  setTimeout(() => node.remove(), bad ? 9000 : 4500);
}

/** Kontextmenü. Einträge: {icon, text, keys, run} oder null als Trennlinie. */
export function menu(event, entries) {
  event.preventDefault();
  document.querySelector('.menu')?.remove();
  const before = document.activeElement;
  const close = () => { box.remove(); removeEventListener('pointerdown', outside, true); };
  const outside = (e) => { if (!box.contains(e.target)) close(); };
  const box = h('div.menu', { role: 'menu' }, entries.filter((e, i, all) => e !== false && !(e === null && (i === 0 || all[i - 1] === null)))
    .map((e) => (e ? h('button', { role: 'menuitem', onclick: () => { close(); before?.focus?.(); e.run(); } }, icon(e.icon || 'blank'), e.text, e.keys && h('kbd', e.keys)) : h('hr'))));
  box.onkeydown = (e) => {
    const all = [...box.querySelectorAll('button')], at = all.indexOf(document.activeElement);
    if (e.key === 'Escape') { close(); before?.focus?.(); }
    else if (e.key === 'ArrowDown') all[(at + 1) % all.length].focus();
    else if (e.key === 'ArrowUp') all[(at - 1 + all.length) % all.length].focus();
    else return;
    e.preventDefault(); e.stopPropagation();
  };
  document.body.append(box);
  const rect = event.currentTarget?.classList?.contains('filter') ? event.currentTarget.getBoundingClientRect() : { left: event.clientX, bottom: event.clientY };
  box.style.left = `${Math.min(rect.left, innerWidth - box.offsetWidth - 8)}px`;
  box.style.top = `${Math.max(8, Math.min(rect.bottom, innerHeight - box.offsetHeight - 8))}px`;
  box.querySelector('button')?.focus({ preventScroll: true });
  addEventListener('pointerdown', outside, true);
}

const match = (text, words) => words.every((w) => text.includes(w));
export const plain = (text) => text.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replaceAll('ß', 'ss');

/**
 * Auswahl mit Suchfeld. `items`: Liste oder async (text) => Liste von {text, detail, icon, on, run}.
 * multi: Einträge umschalten, Feld bleibt offen. create: (text) => legt Neues an.
 */
export function quickPick({ placeholder, items, multi, create, createText, value = '' }) {
  document.querySelector('.quick')?.remove();
  const before = document.activeElement;
  const input = h('input', { type: 'text', placeholder, ariaLabel: placeholder, spellcheck: false, value });
  const list = h('div.hits', { role: 'listbox' });
  const box = h('div.quick', input, list);
  let hits = [], at = 0, turn = 0;
  const close = () => { box.remove(); removeEventListener('pointerdown', outside, true); before?.focus?.({ preventScroll: true }); };
  const outside = (e) => { if (!box.contains(e.target)) close(); };
  const draw = () => {
    list.replaceChildren(...(hits.length ? hits.map((item, i) => h('button.hit' + (i === at ? '.cur' : ''), { role: 'option', tabIndex: -1, onclick: () => choose(i) },
      multi && h('span.tick', item.on && icon('check')), item.color && h('i', { className: item.rider ? 'rider' : 'dot', style: color(item.color) }), item.kind ? typeIcon(item.kind) : item.icon && icon(item.icon),
      h('span.cut', item.text), h('small.cut.grow', item.detail || ''), item.keys && h('kbd', item.keys))) : [h('div.say', 'Keine Treffer')]));
    list.children[at]?.scrollIntoView?.({ block: 'nearest' });
  };
  const load = async () => {
    const mine = ++turn, text = input.value.trim(), words = plain(text).split(/\s+/).filter(Boolean);
    const all = typeof items === 'function' ? await items(text) : items.filter((i) => match(plain(`${i.text} ${i.detail || ''}`), words));
    if (mine !== turn) return;
    hits = [...all];
    if (create && text && !hits.some((i) => plain(i.text) === plain(text))) hits.push({ text: `${createText || 'Neu anlegen'}: ${text}`, icon: 'add', make: text });
    at = Math.min(at, Math.max(0, hits.length - 1));
    draw();
  };
  const choose = async (i) => {
    const item = hits[i];
    if (!item) return;
    if (!multi) close();
    if (item.make) { const made = await create(item.make); if (multi && made) { items = [...items, { ...made, on: true }]; input.value = ''; } }
    else { if (multi) item.on = !item.on; await item.run(item.on); }
    if (multi) { at = i; load(); input.focus(); }
  };
  input.oninput = () => { at = 0; load(); };
  box.onkeydown = (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') close();
    else if (e.key === 'ArrowDown') { at = (at + 1) % Math.max(1, hits.length); draw(); }
    else if (e.key === 'ArrowUp') { at = (at - 1 + hits.length) % Math.max(1, hits.length); draw(); }
    else if (e.key === 'Enter') choose(at);
    else return;
    e.preventDefault();
  };
  document.body.append(box);
  addEventListener('pointerdown', outside, true);
  input.focus(); input.select();
  load();
}

/** Dialog mit optionalem Namensfeld, Farbwahl und Auswahl ([Wert, Text]). Liefert null bei Abbruch. */
export function ask({ title, text, ok, danger, name, tint, choices }) {
  return new Promise((done) => {
    const before = document.activeElement;
    const end = (value) => { veil.remove(); before?.focus?.({ preventScroll: true }); done(value); };
    const field = name !== undefined && h('input', { type: 'text', value: name, ariaLabel: 'Name' });
    const select = choices && h('select', { ariaLabel: 'Art' }, choices.map(([value, label]) => h('option', { value }, label)));
    const finish = () => { if (field && !field.value.trim()) return field.focus(); end({ name: field ? field.value.trim() : '', color: tint, choice: select?.value }); };
    const colors = tint && h('div.colors', COLORS.map((c) => h('button' + (c === tint ? '.on' : ''), { type: 'button', title: c, ariaLabel: `Farbe ${c}`, style: color(c),
      onclick: (e) => { tint = c; for (const b of colors.children) b.classList.toggle('on', b === e.currentTarget); } })));
    const veil = h('div.veil', h('form.dialog', { role: 'dialog', ariaLabel: title, onsubmit: (e) => { e.preventDefault(); finish(); } },
      h('h2', title), text && h('p', text), field, select, colors,
      h('div.actions', h('button.btn', { type: 'button', onclick: () => end(null) }, 'Abbrechen'), h('button.btn' + (danger ? '.danger' : '.main'), { type: 'submit' }, ok))));
    veil.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') end(null); };
    document.body.append(veil);
    if (field) { field.focus(); field.select(); } else veil.querySelector('.actions .btn').focus();
  });
}
