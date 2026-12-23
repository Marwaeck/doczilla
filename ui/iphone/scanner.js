// Scanner: Kamera mit Randerkennung, mehrere Seiten, Zuschnitt von Hand, danach als ein PDF in den Ausgang.
import { h, icon, plural, toast } from '../js/dom.js';
import { call, post } from './net.js';
import { convex } from './scan.js';

let worker = null, count = 0;
const open = new Map();
function compute(job, rest, transfer = []) {
  if (!worker) {
    worker = new Worker('/iphone/worker.js', { type: 'module' });
    worker.onmessage = ({ data }) => { const [done, fail] = open.get(data.id); open.delete(data.id); data.failed ? fail(new Error(data.failed)) : done(data.done); };
    worker.onerror = () => { for (const [, fail] of open.values()) fail(new Error('Der Scanner ist ausgefallen.')); open.clear(); worker = null; };
  }
  return new Promise((done, fail) => { open.set(++count, [done, fail]); worker.postMessage({ id: count, job, ...rest }, transfer); });
}

const MODES = [['doc', 'Dokument'], ['gray', 'Grau'], ['photo', 'Foto']];
const WHOLE = [[0, 0], [1, 0], [1, 1], [0, 1]];
const usual = () => { try { return localStorage.getItem('modus') || 'doc'; } catch { return 'doc'; } };
export const scanName = () => `Scan ${new Date().toLocaleString('sv-SE', { dateStyle: 'short', timeStyle: 'short' }).replace(':', '.')}`;

/** Zeichnet die fertige Seite neu, sobald sich Ecken, Drehung oder Darstellung ändern. */
function render(page) {
  const mine = (page.turnNumber = (page.turnNumber || 0) + 1);
  page.ready = compute('page', { photo: page.photo, corners: page.corners, turn: page.turn, mode: page.mode }).then((blob) => {
    if (mine !== page.turnNumber) return page.ready;
    if (page.url) URL.revokeObjectURL(page.url);
    page.out = blob;
    page.url = URL.createObjectURL(blob);
    page.changed?.();
  });
  page.ready.catch(() => { page.broken = true; page.changed?.(); });
  return page.ready;
}

/** Neue Seite: Der Mac erkennt das Blatt am zuverlässigsten. Antwortet er nicht gleich, zählt die eigene Erkennung. */
function addPage(photo, seen) {
  const page = { photo, corners: seen || null, turn: 0, mode: usual() };
  const asked = (async () => {
    const small = await compute('small', { photo });
    const own = seen || await compute('find', { photo });
    const mac = await call('corners', small, { raw: true, wait: 2500 }).catch(() => null);
    return mac?.corners ? [0, 2, 4, 6].map((i) => [mac.corners[i], mac.corners[i + 1]]) : own;
  })();
  page.found = asked.then((corners) => { if (!page.touched) page.corners = corners && convex(corners) ? corners : null; return render(page); }).catch(() => render(page));
  page.found.catch(() => {});
  return page;
}

/** Öffnet den Scanner. `photos`: Bilder aus der Mediathek statt Kamera. */
export function openScanner({ photos, onSent }) {
  const pages = [];
  const box = h('section.scanner', { role: 'dialog', ariaLabel: 'Scanner' });
  let stream = null, timer = 0, gone = false;
  const stopCamera = () => { clearTimeout(timer); for (const track of stream?.getTracks() || []) track.stop(); stream = null; };
  const close = () => { gone = true; stopCamera(); for (const page of pages) if (page.url) URL.revokeObjectURL(page.url); box.remove(); removeEventListener('visibilitychange', sleep); };
  const leave = () => { if (!pages.length || confirm(`${plural(pages.length, 'Seite', 'Seiten')} verwerfen?`)) close(); };
  const sleep = () => { if (document.hidden) stopCamera(); else if (box.dataset.view === 'camera') camera(); };

  const strip = () => h('div.strip', pages.map((page, i) => {
    const cell = h('button.sheet', { ariaLabel: `Seite ${i + 1} bearbeiten`, onclick: () => edit(page) });
    page.changed = () => cell.replaceChildren(page.url ? h('img', { src: page.url, alt: '' }) : icon(page.broken ? 'warning' : 'loading', page.broken ? '' : 'spin'), h('span.no', String(i + 1)));
    page.changed();
    return cell;
  }));

  async function camera() {
    stopCamera();
    box.dataset.view = 'camera';
    const video = h('video', { playsInline: true, muted: true, autoplay: true }), frame = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), shape = document.createElementNS('http://www.w3.org/2000/svg', 'polygon');
    frame.setAttribute('viewBox', '0 0 1 1'); frame.setAttribute('preserveAspectRatio', 'none'); frame.append(shape);
    const stage = h('div.stage', video, frame), low = h('div.low', strip()), hint = h('p.hint', 'Lege das Blatt auf einen dunkleren Untergrund.');
    const shutter = h('button.shutter', { ariaLabel: 'Seite aufnehmen', disabled: true, onclick: () => shoot() });
    const done = h('button.big', { disabled: !pages.length, onclick: () => { stopCamera(); review(); } }, 'Weiter');
    box.replaceChildren(h('header', h('button.flat', { onclick: leave }, 'Abbrechen'), h('strong', pages.length ? plural(pages.length, 'Seite', 'Seiten') : 'Scannen')), h('div.view', stage, hint), low, h('div.trigger', h('span'), shutter, done));
    let seen = null, seenAt = 0;
    async function shoot() {
      shutter.disabled = true;
      const canvas = h('canvas', { width: video.videoWidth, height: video.videoHeight });
      canvas.getContext('2d').drawImage(video, 0, 0);
      stage.classList.add('flash');
      const photo = await new Promise((ok) => canvas.toBlob(ok, 'image/jpeg', 0.93));
      setTimeout(() => stage.classList.remove('flash'), 160);
      shutter.disabled = false;
      if (!photo) return toast('Das Foto ist nicht gelungen. Versuch es noch einmal.', { bad: true });
      pages.push(addPage(photo, Date.now() - seenAt < 700 ? seen : null));
      low.replaceChildren(strip());
      low.firstChild.scrollLeft = 1e6;
      box.querySelector('header strong').textContent = plural(pages.length, 'Seite', 'Seiten');
      done.disabled = false;
    }
    try {
      if (!navigator.mediaDevices?.getUserMedia) throw new Error('keine Kamera');
      const got = await navigator.mediaDevices.getUserMedia({ audio: false, video: { facingMode: { ideal: 'environment' }, width: { ideal: 3840 }, height: { ideal: 2160 } } });
      if (gone || box.dataset.view !== 'camera') { for (const track of got.getTracks()) track.stop(); return; }
      stream = got;
      video.srcObject = got;
      await video.play();
    } catch {
      if (gone) return;
      // Ohne Erlaubnis für das Livebild bleibt die Kamera-App von iOS.
      stage.replaceChildren(h('div.say', h('p', 'Das Livebild der Kamera ist nicht freigegeben.'), pickButton('Mit der Kamera-App aufnehmen', { capture: 'environment' })));
      hint.remove();
      return;
    }
    const fit = () => { stage.style.aspectRatio = `${video.videoWidth} / ${video.videoHeight}`; stage.style.setProperty('--quer', video.videoWidth / video.videoHeight); };
    fit(); video.onresize = fit;
    shutter.disabled = false;
    const small = h('canvas'), pen = small.getContext('2d', { willReadFrequently: true });
    const look = async () => {
      if (!stream || gone) return;
      const scale = 360 / Math.max(video.videoWidth, video.videoHeight);
      small.width = video.videoWidth * scale; small.height = video.videoHeight * scale;
      if (small.width && small.height) {
        pen.drawImage(video, 0, 0, small.width, small.height);
        const { data, width, height } = pen.getImageData(0, 0, small.width, small.height);
        const corners = await compute('look', { image: { data, width, height } }, [data.buffer]).catch(() => null);
        if (corners) { seen = corners; seenAt = Date.now(); }
        shape.setAttribute('points', (corners || []).map((p) => p.join(',')).join(' '));
        hint.classList.toggle('off', !!corners);
      }
      timer = setTimeout(look, 180);
    };
    look();
  }

  function pickButton(text, extra) {
    const input = h('input', { type: 'file', accept: 'image/*', multiple: !extra?.capture, hidden: true, onchange: () => { take([...input.files]); input.value = ''; } });
    if (extra?.capture) input.setAttribute('capture', extra.capture);
    return h('button.big', { onclick: () => input.click() }, text, input);
  }
  const take = (files) => { for (const file of files) pages.push(addPage(file)); if (pages.length) review(); };

  function review() {
    box.dataset.view = 'review';
    const name = h('input', { type: 'text', value: box.dataset.name || scanName(), ariaLabel: 'Name', enterKeyHint: 'done', autocomplete: 'off', oninput: () => { box.dataset.name = name.value; }, onfocus: () => name.select() });
    const single = h('input', { type: 'checkbox' });
    const send = h('button.big.wide', { onclick: async () => {
      send.disabled = true;
      send.textContent = 'Seiten werden vorbereitet …';
      try {
        await Promise.all(pages.map((page) => page.found.then(() => page.ready)));
        const title = name.value.trim() || scanName();
        if (single.checked) for (const [i, page] of pages.entries()) await post({ name: `${title} ${i + 1}`, pages: [page.out] });
        else await post({ name: title, pages: pages.map((page) => page.out) });
        close();
        onSent();
      } catch (error) {
        const at = pages.findIndex((page) => page.broken);
        toast(at >= 0 ? `Seite ${at + 1} lässt sich nicht lesen. Entferne sie und nimm sie neu auf.` : `Der Scan ließ sich nicht sichern: ${error.message}`, { bad: true });
        review();
      }
    } }, 'An den Mac senden');
    box.replaceChildren(h('header', h('button.flat', { onclick: leave }, 'Abbrechen'), h('strong', plural(pages.length, 'Seite', 'Seiten'))),
      h('div.grid', pages.map((page, i) => {
        const cell = h('button.sheet', { ariaLabel: `Seite ${i + 1} bearbeiten`, onclick: () => edit(page) });
        page.changed = () => cell.replaceChildren(page.url ? h('img', { src: page.url, alt: '' }) : icon(page.broken ? 'warning' : 'loading', page.broken ? '' : 'spin'), h('span.no', String(i + 1)));
        page.changed();
        return cell;
      }), h('button.sheet.more', { onclick: camera }, icon('add'), 'Weitere Seite')),
      h('div.finish', h('label', 'Name', name), pages.length > 1 && h('label.check', single, 'Jede Seite als eigenes PDF'), send));
  }

  /** Seite bearbeiten: Ecken ziehen, drehen, Darstellung wählen, löschen */
  function edit(page) {
    const from = box.dataset.view;
    stopCamera();
    box.dataset.view = 'edit';
    const photo = URL.createObjectURL(page.photo), corners = (page.corners || WHOLE).map((p) => [...p]);
    const back = () => { URL.revokeObjectURL(photo); if (!pages.length || from === 'camera') camera(); else review(); };
    const stage = h('div.stage.crop'), image = h('img', { src: photo, alt: 'Aufnahme', onload: () => { stage.style.aspectRatio = `${image.naturalWidth} / ${image.naturalHeight}`; stage.style.setProperty('--quer', image.naturalWidth / image.naturalHeight); } });
    const frame = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), shape = document.createElementNS('http://www.w3.org/2000/svg', 'polygon');
    frame.setAttribute('viewBox', '0 0 1 1'); frame.setAttribute('preserveAspectRatio', 'none'); frame.append(shape);
    const place = () => { shape.setAttribute('points', corners.map((p) => p.join(',')).join(' ')); shape.classList.toggle('bad', !convex(corners)); grips.forEach((grip, i) => { grip.style.left = `${corners[i][0] * 100}%`; grip.style.top = `${corners[i][1] * 100}%`; }); };
    const grips = corners.map((corner, i) => h('button.grip', { ariaLabel: ['Ecke links oben', 'Ecke rechts oben', 'Ecke rechts unten', 'Ecke links unten'][i],
      onpointerdown: (e) => { const r = stage.getBoundingClientRect(); e.currentTarget.setPointerCapture(e.pointerId); e.currentTarget.start = [e.clientX - corner[0] * r.width, e.clientY - corner[1] * r.height]; },
      onpointermove: (e) => { const { start } = e.currentTarget, r = stage.getBoundingClientRect(); if (!start) return; corner[0] = Math.min(1, Math.max(0, (e.clientX - start[0]) / r.width)); corner[1] = Math.min(1, Math.max(0, (e.clientY - start[1]) / r.height)); page.touched = true; place(); },
      onpointerup: (e) => { e.currentTarget.start = null; }, onpointercancel: (e) => { e.currentTarget.start = null; } }));
    stage.append(image, frame, ...grips);
    place();
    let { turn, mode } = page;
    const modes = h('div.modes', { role: 'group', ariaLabel: 'Darstellung' }, MODES.map(([key, text]) => h('button' + (key === mode ? '.on' : ''), { ariaPressed: String(key === mode), onclick: (e) => { mode = key; for (const b of modes.children) { b.classList.toggle('on', b === e.currentTarget); b.ariaPressed = String(b === e.currentTarget); } } }, text)));
    const turned = h('button.flat', { onclick: () => { turn = (turn + 90) % 360; turned.lastChild.textContent = turn ? `Drehen (${turn}°)` : 'Drehen'; } }, icon('refresh'), h('span', turn ? `Drehen (${turn}°)` : 'Drehen'));
    box.replaceChildren(h('header', h('button.flat', { onclick: back }, 'Zurück'), h('strong', `Seite ${pages.indexOf(page) + 1}`), h('button.flat.strong', { onclick: () => {
      if (!convex(corners)) return toast('Die Ecken kreuzen sich. Zieh sie bitte auseinander.', { bad: true });
      Object.assign(page, { corners, turn, mode, touched: true });
      try { localStorage.setItem('modus', mode); } catch { /* ohne Speicher gilt die Wahl nur jetzt */ }
      page.found = page.found.catch(() => {}).then(() => render(page));
      back();
    } }, 'Fertig')), h('div.view', stage), modes,
      h('div.edits', h('button.flat', { onclick: () => { WHOLE.forEach((p, i) => { corners[i][0] = p[0]; corners[i][1] = p[1]; }); page.touched = true; place(); } }, icon('screen-full'), h('span', 'Ganzes Bild')), turned,
        h('button.flat.bad', { onclick: () => { pages.splice(pages.indexOf(page), 1); if (page.url) URL.revokeObjectURL(page.url); back(); } }, icon('trash'), h('span', 'Entfernen'))));
  }

  document.body.append(box);
  addEventListener('visibilitychange', sleep);
  if (photos) take(photos); else camera();
}
