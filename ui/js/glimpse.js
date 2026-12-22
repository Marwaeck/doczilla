// Kacheln der Galerie: Bild der Datei, sonst ein Auszug, sonst ein Blatt mit der Dateiendung.
import { h, icon, number, typeIcon } from './dom.js';
import { api, url } from './store.js';

const known = new Map(); // Auszüge und Fehlschläge, damit beim Blättern nichts zweimal gelesen wird
const extOf = (name) => (/[^.]\.([^.\s]{1,12})$/.exec(name)?.[1] || '').toLowerCase();
const PLAYABLE = ['mp4', 'm4v', 'mov', 'webm'], DIRECT = ['svg', 'avif', 'heic', 'heif'];

const paper = (cls, ext, ...rest) => h(`div.leaf.${cls}`, rest, ext && h('b.ext', ext));
const sheet = (r, ext) => paper('blank', ext, typeIcon(r.kind));

function drawing(data, r, ext) {
  const text = (lines) => h('div.lines', lines.join('\n'));
  switch (data.type) {
    case 'text': return paper(data.code ? 'code' : 'prose', ext, text(data.lines));
    case 'table': return paper('grid', ext, h('table', data.rows.map((row) => h('tr', row.map((cell) => h('td', cell))))));
    case 'mail': return paper('letter', ext, h('div.from.cut', data.from), h('div.subject', data.subject || 'Ohne Betreff'),
      data.files.map((name) => h('div.file.cut', icon('attach'), name)), text(data.lines));
    case 'list': return paper('prose', ext, h('div.subject', data.total === 1 ? '1 Eintrag' : `${number(data.total)} Einträge`), text(data.names));
    case 'sound': return paper('blank', ext, typeIcon(r.kind), data.title && h('div.subject', data.title), data.artist && h('div', data.artist),
      data.seconds ? h('div.num', `${Math.floor(data.seconds / 60)}:${String(data.seconds % 60).padStart(2, '0')}`) : null);
    default: return sheet(r, ext);
  }
}

const loaded = (node, event, src) => new Promise((done, fail) => { node[event] = () => done(node); node.onerror = fail; node.src = src; });
const image = (src) => loaded(h('img', { alt: '', draggable: false }), 'onload', src);

async function best(r, ext) {
  try { return await image(url(`thumb/${r.id}/320`)); } catch { /* kein Vorschaubild */ }
  if (DIRECT.includes(ext)) try { return await image(url(`file/${r.id}`)); } catch { /* beschädigt */ }
  if (PLAYABLE.includes(ext)) try { return await loaded(h('video', { muted: true, preload: 'metadata', draggable: false }), 'onloadeddata', url(`file/${r.id}#t=1`)); } catch { /* unbekannter Codec */ }
  return null;
}

/** Füllt eine Kachel. Das Blatt steht sofort da und wird ersetzt, sobald es Besseres gibt. */
export function fill(pic, r) {
  const ext = extOf(r.name), key = `${r.id}-${r.modified}`;
  if (known.has(key)) return pic.replaceChildren(drawing(known.get(key), r, ext));
  pic.replaceChildren(sheet(r, ext));
  if (r.cloud || r.missing) return;
  (async () => {
    const node = await best(r, ext);
    if (node) return pic.replaceChildren(node);
    let data;
    try { data = await api('glimpse', { id: r.id }); } catch { return; }
    if (known.size > 2000) known.clear();
    known.set(key, data);
    pic.replaceChildren(drawing(data, r, ext));
  })();
}
