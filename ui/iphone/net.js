// Verbindung zum Mac und Ausgang für Belege. Ein Beleg bleibt auf dem iPhone, bis der Mac ihn bestätigt hat.

export class Away extends Error {}
export class Unpaired extends Error {}

export async function call(path, body, { raw, wait = 20000 } = {}) {
  let answer;
  try {
    answer = await fetch(`/api/${path}`, { method: body === undefined ? 'GET' : 'POST', credentials: 'same-origin', signal: AbortSignal.timeout(wait),
      ...(body !== undefined && (raw ? { body } : { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })) });
  } catch { throw new Away('Dein Mac ist gerade nicht erreichbar.'); }
  // 403 heißt: Der Zugang auf dem Mac ist aus oder die Anfrage kam über einen fremden Weg.
  if (answer.status === 403) throw new Away('DocZilla auf deinem Mac nimmt gerade keine Verbindung an.');
  const value = await answer.json().catch(() => ({}));
  if (answer.status === 401) throw new Unpaired(value.error);
  if (!answer.ok) throw new Error(value.error || 'Das hat nicht geklappt.');
  return value;
}

function store(mode, work) {
  return new Promise((done, fail) => {
    const open = indexedDB.open('doczilla', 1);
    open.onupgradeneeded = () => open.result.createObjectStore('ausgang', { keyPath: 'id' });
    open.onerror = () => fail(open.error);
    open.onsuccess = () => {
      const db = open.result, tx = db.transaction('ausgang', mode), request = work(tx.objectStore('ausgang'));
      tx.oncomplete = () => { db.close(); done(request.result); };
      tx.onerror = tx.onabort = () => { db.close(); fail(tx.error || new Error('Auf dem iPhone ist kein Platz mehr.')); };
    };
  });
}

export const waiting = () => store('readonly', (s) => s.getAll()).then((list) => list.sort((a, b) => a.at - b.at)).catch(() => []);
export const forget = (id) => store('readwrite', (s) => s.delete(id));

/** Legt einen Beleg in den Ausgang: {name, pages: [Blob]} oder {name, file: Blob}. */
export async function post(letter) {
  const id = [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, '0')).join('');
  await store('readwrite', (s) => s.put({ id, at: Date.now(), ...letter }));
  return id;
}

let sending = null;
/** Schickt alles aus dem Ausgang. Liefert die Namen auf dem Mac und lässt liegen, was nicht ankam. */
export function flush(step = () => {}) {
  sending ||= (async () => {
    const names = [];
    try {
      for (const letter of await waiting()) {
        step(letter);
        const form = new FormData();
        form.append('id', letter.id);
        form.append('name', letter.name);
        for (const page of letter.pages || []) form.append('page', page, 'seite.jpg');
        if (letter.file) form.append('file', letter.file, 'beleg');
        try { names.push((await call('receive', form, { raw: true, wait: 300000 })).name); }
        catch (error) {
          if (error instanceof Away || error instanceof Unpaired) throw error;
          // Der Mac hat den Beleg abgelehnt. Er bleibt mit dem Grund im Ausgang stehen.
          await store('readwrite', (s) => s.put({ ...letter, error: error.message }));
          continue;
        }
        await forget(letter.id);
      }
      return names;
    } finally { sending = null; }
  })();
  return sending;
}
