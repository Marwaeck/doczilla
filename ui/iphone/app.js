// DocZilla fürs iPhone: Belege schicken, Dokumente suchen und ansehen.
import { color, dueText, h, icon, isoDay, money, plural, size, typeIcon } from '../js/dom.js';
import { Away, call, flush, forget, post, Unpaired, waiting } from './net.js';
import { openScanner } from './scanner.js';

const app = document.querySelector('#app');
const home = matchMedia('(display-mode: standalone)').matches || navigator.standalone === true;
const S = { scope: 'all', category: null, tag: null, text: '', limit: 60, rows: [], more: false, state: null, away: false };

function toast(text, bad) {
  const node = h('div.toast' + (bad ? '.bad' : ''), text);
  document.querySelector('#toasts').append(node);
  setTimeout(() => node.remove(), bad ? 7000 : 3500);
}

/** Fehler zeigen. Eine verlorene Kopplung führt zurück zum Koppeln, ein schlafender Mac nur zu einem Hinweis. */
function trouble(error) {
  if (error instanceof Unpaired) return pairing();
  if (error instanceof Away) { S.away = true; return drawBar(); }
  toast(error.message, true);
}

// Koppeln

function pairing(text) {
  const field = h('input', { type: 'text', autocapitalize: 'characters', autocomplete: 'one-time-code', autocorrect: 'off', spellcheck: false, maxLength: 9, placeholder: 'ABCD EFGH', ariaLabel: 'Code' });
  const button = h('button.big.wide', { type: 'submit' }, 'Koppeln');
  app.replaceChildren(h('form.pair', { onsubmit: async (e) => { e.preventDefault(); button.disabled = true; if (!await redeem(field.value)) button.disabled = false; } },
    h('img', { src: '/iphone/icon.png', alt: '', width: 72, height: 72 }), h('h1', 'Mit deinem Mac koppeln'),
    h('p', text || 'Öffne DocZilla auf dem Mac, dann Einstellungen, iPhone, „iPhone koppeln …“. Gib hier den Code ein, der dort steht.'), field, button));
}

async function redeem(code) {
  try {
    await call('pair', { code });
    await start();
    if (!home) await moveHome();
    return true;
  } catch (error) { toast(error.message, true); return false; }
}

/** Safari und das Symbol auf dem Home-Bildschirm teilen sich keine Anmeldung. Die Adresse trägt deshalb kurz einen neuen Code. */
async function moveHome() {
  const { code } = await call('transfer', {});
  history.replaceState(null, '', `/?umzug=${code}`);
  const sheet = h('div.veil', h('div.sheetbox', h('h2', 'Auf den Home-Bildschirm legen'),
    h('ol', h('li', 'Tippe in Safari auf „Teilen“.'), h('li', 'Wähle „Zum Home-Bildschirm“ und bestätige.'), h('li', 'Öffne DocZilla in den nächsten zehn Minuten einmal über das neue Symbol.')),
    h('p.soft', 'Danach ist auch das Symbol gekoppelt. Später fragt es sonst nach einem neuen Code vom Mac.'), h('button.big.wide', { onclick: () => sheet.remove() }, 'Verstanden')));
  document.body.append(sheet);
}

// Übersicht

const list = h('div.list'), bar = h('div.notice', { hidden: true }), chips = h('nav.chips', { ariaLabel: 'Bereiche' });
const search = h('input', { type: 'search', placeholder: 'Suchen', ariaLabel: 'Dokumente durchsuchen', autocomplete: 'off', autocorrect: 'off', spellcheck: false, enterKeyHint: 'search', oninput: () => { clearTimeout(search.timer); search.timer = setTimeout(() => { S.text = search.value; load(true); }, 250); }, onkeydown: (e) => { if (e.key === 'Enter') search.blur(); } });

function overview() {
  const pdfs = h('input', { type: 'file', accept: 'application/pdf,image/*', multiple: true, hidden: true, onchange: () => { const files = [...pdfs.files]; pdfs.value = ''; upload(files); } });
  app.replaceChildren(h('header.top', h('label.search', icon('search'), search), chips), bar, h('main', list),
    h('footer.dock', h('button.big.scan', { onclick: () => openScanner({ onSent: deliver }) }, icon('device-camera'), 'Scannen'), h('button.big.second', { onclick: () => pdfs.click() }, icon('cloud-upload'), 'Dateien', pdfs)));
}

async function start() {
  if (!app.querySelector('.dock')) overview();
  drawChips();
  await Promise.all([load(true), refreshState()]);
  deliver();
}

async function refreshState() { try { S.state = await call('state'); S.away = false; drawChips(); drawBar(); } catch (error) { trouble(error); } }

function drawChips() {
  const chip = (text, on, run, count) => h('button.chip' + (on ? '.on' : ''), { ariaPressed: String(!!on), onclick: run }, text, count ? h('small', String(count)) : null);
  const scope = (key, text, count) => chip(text, S.scope === key, () => { S.scope = key; drawChips(); load(true); }, count);
  const { counts = {}, categories = [], tags = [] } = S.state || {};
  const chooser = (key, title, entries) => {
    const now = entries.find((e) => e.id === S[key]);
    return entries.length > 0 && h('label.chip' + (now ? '.on' : ''), now?.name || title, icon('chevron-down'), h('select', { ariaLabel: title, onchange: (e) => { S[key] = e.target.value ? Number(e.target.value) : null; drawChips(); load(true); } },
      h('option', { value: '' }, `${title}: alle`), entries.map((e) => h('option', { value: e.id, selected: e.id === S[key] }, e.name))));
  };
  chips.replaceChildren(...[scope('all', 'Alle'), scope('invoices', 'Rechnungen', counts.invoices), scope('due', 'Fristen', counts.due), counts.favorites > 0 && scope('favorites', 'Favoriten'), counts.mail > 0 && scope('mail', 'E-Mails'), chooser('category', 'Kategorie', categories), chooser('tag', 'Tag', tags)].filter(Boolean));
}

let turn = 0;
async function load(fresh) {
  const mine = ++turn;
  if (fresh) S.limit = 60;
  try {
    const { rows, more } = await call('documents', { text: S.text, scope: S.scope, category: S.category, tag: S.tag, limit: S.limit });
    if (mine !== turn) return;
    Object.assign(S, { rows, more, away: false });
    drawBar(); drawList();
    if (fresh) scrollTo(0, 0);
  } catch (error) { if (mine === turn) trouble(error); }
}

const names = (key) => new Map((S.state?.[key] || []).map((e) => [e.id, e]));

function drawList() {
  const categories = names('categories');
  const row = (r) => {
    const thumb = h('span.thumb', typeIcon(r.kind)), money_ = r.invoice?.cents != null ? money(r.invoice.cents, r.invoice.currency) : '';
    if (!r.cloud && !r.missing && r.kind !== 'mail') { const image = new Image(); image.alt = ''; image.hidden = true; image.onload = () => { image.hidden = false; thumb.replaceChildren(image); }; image.onerror = () => image.remove(); image.src = `/api/documents/${r.id}/thumb?size=160`; thumb.append(image); }
    return h('button.row', { onclick: () => location.hash = `dokument-${r.id}`, style: color(categories.get(r.category)?.color) }, r.category && h('i.rider'), thumb,
      h('span.what', h('strong', r.name), h('span.soft', S.scope === 'due' && r.due ? dueText(r.due) : r.sender || categories.get(r.category)?.name || size(r.size))),
      h('span.side', h('span', S.scope === 'due' && r.due ? isoDay(r.due) : isoDay(r.day)), money_ && h('span.num', money_)));
  };
  const empty = S.text ? 'Dazu gibt es kein Dokument.' : { invoices: 'Hier erscheinen erkannte Rechnungen.', due: 'Zurzeit ist keine Frist offen.' }[S.scope] || 'Hier erscheinen deine Dokumente. Scanne gleich das erste.';
  list.replaceChildren(...(S.rows.length ? S.rows.map(row) : [h('p.empty', empty)]), ...(S.more ? [h('button.flat.wide', { onclick: () => { S.limit += 120; load(); } }, 'Weitere anzeigen')] : []));
}

async function drawBar() {
  const queue = await waiting(), refused = queue.filter((l) => l.error), rest = queue.length - refused.length;
  const text = S.sending ? `„${S.sending}“ wird gesendet …` : S.away ? `Dein Mac ist nicht erreichbar.${rest ? ` ${plural(rest, 'Beleg wartet', 'Belege warten')} auf dem iPhone.` : ' Scannen geht trotzdem.'}` : rest ? `${plural(rest, 'Beleg wartet', 'Belege warten')} auf den Versand.` : '';
  bar.hidden = !text && !refused.length;
  bar.replaceChildren(...[text && h('p', text, !S.sending && h('button.flat.strong', { onclick: async () => { await refreshState(); await load(); deliver(); } }, 'Erneut versuchen')),
    ...refused.map((l) => h('p.bad', `„${l.name}“: ${l.error}`, h('button.flat', { onclick: async () => { if (confirm(`„${l.name}“ vom iPhone löschen?`)) { await forget(l.id); drawBar(); } } }, 'Verwerfen')))].filter(Boolean));
}

// Senden

async function deliver() {
  try {
    const sent = await flush((letter) => { S.sending = letter.name; drawBar(); });
    S.sending = null; S.away = false;
    if (sent.length) { toast(sent.length === 1 ? `„${sent[0]}“ liegt auf deinem Mac.` : `${sent.length} Belege liegen auf deinem Mac.`); S.scope === 'all' && !S.text ? load() : refreshState(); }
  } catch (error) { S.sending = null; trouble(error); }
  drawBar();
}

/** PDFs gehen unverändert an den Mac. Bilder kommen erst in den Scanner, dort lassen sie sich zuschneiden und zusammenfassen. */
async function upload(files) {
  const photos = files.filter((f) => f.type.startsWith('image/')), rest = files.filter((f) => !photos.includes(f));
  try { for (const file of rest) await post({ name: file.name, file: new Blob([await file.arrayBuffer()], { type: file.type }) }); }
  catch (error) { toast(`Die Datei ließ sich nicht übernehmen: ${error.message}`, true); }
  if (rest.length) deliver();
  if (photos.length) openScanner({ photos, onSent: deliver });
}

// Ein Dokument

let pdfjs = null, closeFile = () => {};
async function showDocument(id) {
  closeFile();
  document.querySelector('.document')?.remove();
  const view = h('div.view'), facts = h('div.facts'), title = h('strong', ' ');
  const box = h('section.document', h('header', h('button.flat', { onclick: () => { if (history.state?.inside) history.back(); else location.hash = ''; } }, icon('chevron-left'), 'Zurück'), title), h('div.scroll', view, facts));
  document.body.append(box);
  let r;
  try { r = await call(`documents/${id}`); } catch (error) { if (error instanceof Unpaired) return pairing(); return view.replaceChildren(h('p.empty', error.message)); }
  title.textContent = r.name;
  const categories = names('categories'), tags = names('tags'), fields = names('fields'), bill = r.invoice;
  const fact = (name, value) => value ? [h('dt', name), h('dd', value)] : [];
  facts.replaceChildren(h('dl', fact('Absender', r.sender), fact('Datum', isoDay(r.day)), fact('Betrag', bill?.cents != null && money(bill.cents, bill.currency)), fact('Rechnungsnummer', bill?.number), fact('Frist', r.due && `${isoDay(r.due)}${r.due_done ? ', erledigt' : `, ${dueText(r.due)}`}`),
    fact('Kategorie', categories.get(r.category)?.name), fact('Tags', (r.tags || []).map((t) => tags.get(t)?.name).filter(Boolean).join(', ')),
    Object.entries(r.fields || {}).map(([key, value]) => { const f = fields.get(Number(key)); return f ? fact(f.name, f.kind === 'date' ? isoDay(value) : f.kind === 'money' ? money(Math.round(Number(value) * 100), 'EUR') : value) : []; }), fact('Notiz', r.note), fact('Größe', size(r.size))),
    r.attachments?.length ? h('div.block', h('h2', 'Anhänge'), r.attachments.map((a) => h('button.line', { onclick: () => fill(view, `documents/${id}/attachments/${a.index}`, a.name, id) }, icon('file'), h('span', a.name), h('small', size(a.size))))) : '',
    r.linked?.length ? h('div.block', h('h2', 'Verknüpft'), r.linked.map((l) => h('button.line', { onclick: () => go(l.id) }, typeIcon(l.kind), h('span', l.name), h('small', isoDay(l.day))))) : '');
  if (r.missing || r.cloud) return view.replaceChildren(h('p.empty', r.cloud ? 'Diese Datei liegt nur in iCloud. Öffne sie einmal auf dem Mac.' : 'Diese Datei fehlt an ihrem Speicherort.'));
  const main = r.kind === 'mail' && r.attachments?.find((a) => /\.pdf$/i.test(a.name));
  if (main) fill(view, `documents/${id}/attachments/${main.index}`, main.name, id); else fill(view, `documents/${id}/file`, r.name, id);
}

async function fill(view, path, name, id) {
  closeFile();
  const url = `/api/${path}`, ext = name.split('.').pop().toLowerCase(), alive = {};
  closeFile = () => { alive.gone = true; alive.end?.(); closeFile = () => {}; };
  view.replaceChildren(h('p.empty', 'Wird geladen …'));
  try {
    if (ext === 'pdf') return await showPdf(view, url, alive);
    if (['jpg', 'jpeg', 'png', 'gif', 'webp', 'heic', 'heif', 'avif', 'bmp', 'tif', 'tiff'].includes(ext)) return view.replaceChildren(h('img.photo', { src: url, alt: name, onerror: () => view.replaceChildren(h('p.empty', 'Dieses Bild kann das iPhone nicht zeigen.')) }));
    if (['mp4', 'm4v', 'mov'].includes(ext)) return view.replaceChildren(h('video.photo', { src: url, controls: true, playsInline: true }));
    if (['mp3', 'm4a', 'aac', 'wav', 'aif', 'aiff', 'flac'].includes(ext)) return view.replaceChildren(h('audio', { src: url, controls: true }));
    const { text } = path.endsWith('/file') ? await call(`documents/${id}/text`) : { text: '' };
    if (alive.gone) return;
    view.replaceChildren(text.trim() ? h('div.text', text) : h('p.empty', 'Für dieses Format gibt es auf dem iPhone keine Ansicht.'));
  } catch (error) { if (!alive.gone) view.replaceChildren(h('p.empty', error.message)); }
}

/** Zeichnet nur Seiten in der Nähe des Ausschnitts und gibt ferne wieder frei, sonst geht dem iPhone der Speicher aus. */
async function showPdf(view, url, alive) {
  if (!pdfjs) { pdfjs = await import('/vendor/pdfjs/pdf.min.mjs'); pdfjs.GlobalWorkerOptions.workerSrc = '/vendor/pdfjs/pdf.worker.min.mjs'; }
  const base = '/vendor/pdfjs/', job = pdfjs.getDocument({ url, cMapUrl: `${base}cmaps/`, cMapPacked: true, standardFontDataUrl: `${base}standard_fonts/`, wasmUrl: `${base}wasm/`, iccUrl: `${base}iccs/`, isEvalSupported: false, disableAutoFetch: true });
  alive.end = () => job.destroy();
  let file;
  try { file = await job.promise; } catch (error) { if (alive.gone) return; throw new Error(error.name === 'PasswordException' ? 'Dieses PDF ist mit einem Passwort geschützt. Öffne es auf dem Mac.' : 'Dieses PDF lässt sich nicht öffnen.'); }
  if (alive.gone) return;
  const first = await file.getPage(1), usual = first.getViewport({ scale: 1 });
  const sheets = Array.from({ length: file.numPages }, (_, i) => { const sheet = h('div.pdfpage', { ariaLabel: `Seite ${i + 1} von ${file.numPages}` }); sheet.style.aspectRatio = `${usual.width} / ${usual.height}`; sheet.number = i + 1; return sheet; });
  const watch = new IntersectionObserver((entries) => entries.forEach(async ({ target: sheet, isIntersecting }) => {
    sheet.near = isIntersecting;
    if (!isIntersecting) return sheet.replaceChildren();
    if (sheet.firstChild) return;
    const page = await file.getPage(sheet.number).catch(() => null);
    if (!page || !sheet.near || sheet.firstChild) return;
    const plain = page.getViewport({ scale: 1 });
    sheet.style.aspectRatio = `${plain.width} / ${plain.height}`;
    // Etwas schärfer als der Bildschirm, damit beim Vergrößern mit zwei Fingern Text lesbar bleibt
    const viewport = page.getViewport({ scale: Math.min((view.clientWidth * devicePixelRatio * 1.6) / plain.width, 3200 / Math.max(plain.width, plain.height)) });
    const canvas = h('canvas', { width: viewport.width, height: viewport.height });
    sheet.replaceChildren(canvas);
    await page.render({ canvasContext: canvas.getContext('2d'), canvas, viewport }).promise.catch(() => {});
  }), { root: view.closest('.scroll'), rootMargin: '120% 0px' });
  alive.end = () => { watch.disconnect(); job.destroy(); };
  view.replaceChildren(...sheets);
  sheets.forEach((sheet) => watch.observe(sheet));
}

const go = (id) => { history.pushState({ inside: true }, '', `#dokument-${id}`); route(); };
function route() {
  const id = location.hash.match(/^#dokument-(\d+)$/)?.[1];
  if (id) { if (history.state === null) history.replaceState({ inside: true }, ''); showDocument(id); }
  else { closeFile(); document.querySelector('.document')?.remove(); }
}
addEventListener('popstate', route);
document.addEventListener('visibilitychange', () => { if (!document.hidden && app.querySelector('.dock') && !document.querySelector('.scanner')) { refreshState(); load(); deliver(); } });

(async () => {
  const code = location.hash.match(/^#([A-Z0-9]{8})$/)?.[1], move = new URLSearchParams(location.search).get('umzug');
  if (code) history.replaceState(null, '', '/');
  navigator.serviceWorker?.register('/sw.js').catch(() => {});
  let paired;
  try { ({ paired } = await call('hello', undefined, { wait: 6000 })); }
  catch { S.away = true; overview(); drawChips(); drawList(); drawBar(); return; }
  if (!paired && (code || (home && move))) {
    if (await redeem(code || move)) return;
    return pairing('Der Code ist abgelaufen. Zeige in DocZilla auf dem Mac unter Einstellungen, iPhone einen neuen Code an und gib ihn hier ein.');
  }
  if (!paired) return pairing();
  await start();
  route();
})();
