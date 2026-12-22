// Apple Mail als Quelle. DocZilla liest das Postfach nur.
import { ask, toast } from './dom.js';
import { api, S, shell } from './store.js';

export const mailbox = () => S.data?.sources.find((s) => s.mailbox);

export async function connectMail() {
  if (!mailbox()) {
    const ok = await ask({ title: 'Apple Mail verbinden?', ok: 'Verbinden', text: 'DocZilla liest die Nachrichten, die Apple Mail auf diesem Mac gespeichert hat, und zeigt alle mit Anhang. Papierkorb, Werbung und Entwürfe bleiben außen vor. Am Postfach ändert sich nichts, und nichts verlässt deinen Mac.' });
    if (!ok) return;
  }
  toast('Das Postfach wird gelesen. Bei vielen E-Mails dauert das einen Moment.');
  const { access } = await api('mail_connect');
  if (access) return toast('Apple Mail ist verbunden. Die Anhänge erscheinen nach und nach.');
  if (await ask({ title: 'macOS braucht deine Erlaubnis', ok: 'Systemeinstellungen öffnen', text: 'Das Postfach ist geschützt. Schalte in den Systemeinstellungen unter „Festplattenvollzugriff“ DocZilla ein. Danach startet DocZilla neu, und du wählst noch einmal „Verbinden“.\n\nNach einem Update von DocZilla kann macOS diese Erlaubnis erneut verlangen.' })) await shell('open_disk_access');
}
export async function disconnectMail() {
  if (await ask({ title: 'Apple Mail trennen?', ok: 'Trennen', text: 'Die E-Mails verschwinden aus DocZilla. In Apple Mail ändert sich nichts. Deine Tags und Notizen dazu bleiben gespeichert, falls du das Postfach wieder verbindest.' })) await api('source_remove', { id: mailbox().id });
}
