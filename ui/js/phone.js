// DocZilla fürs iPhone: einschalten, einrichten, Geräte entfernen.
import { ask, h, icon, moment, toast } from './dom.js';
import { fire, listen, shell } from './store.js';

let status = null;
export async function loadPhone() { status = await shell('phone_status'); fire('phone'); }
listen('iphone', () => { loadPhone(); toast('Dein iPhone ist gekoppelt.'); });

async function turn(on) {
  try { await shell('phone_on', { on }); } finally { await loadPhone(); }
  if (on && status?.running && !status.devices.length) setupPhone();
}

export function phoneSettings(setting) {
  if (!status) return [];
  const { running, host, port, inbox, devices, renew } = status;
  return [
    h('h2', 'iPhone'),
    setting('Zugang fürs iPhone', running ? `Eingeschaltet unter ${host}:${port}. Dein Mac muss dafür an und wach sein.` : 'Belege scannen, Dokumente suchen und ansehen, direkt im Browser des iPhones. Die Verbindung ist verschlüsselt und bleibt in deinem Heimnetz. Zugriff haben nur Geräte, die du hier koppelst.',
      h('input', { type: 'checkbox', ariaLabel: 'Zugang fürs iPhone', checked: running, onchange: (e) => turn(e.target.checked) })),
    running && renew && setting('Zertifikat erneuern', 'Der Name oder die Adresse deines Macs hat sich geändert, oder das Zertifikat läuft bald ab. Danach richtest du das iPhone neu ein.', h('button.btn.main', { onclick: renewPhone }, 'Erneuern …')),
    running && setting('iPhone koppeln', 'In drei Schritten, einmal je Gerät.', h('button.btn', { onclick: setupPhone }, 'iPhone koppeln …')),
    ...devices.map((d) => setting(d.name, `Gekoppelt am ${moment(d.added)}, zuletzt gesehen ${moment(d.seen)}`, h('button.btn', { onclick: () => removePhone(d) }, 'Entfernen …'))),
    (running || devices.length > 0) && setting('Eingang', `${inbox}. Hier landen Belege vom iPhone als neue Dateien.`, h('button.btn', { onclick: async () => { if (await shell('choose_phone_inbox')) loadPhone(); } }, 'Anderen Ordner wählen …')),
  ].filter(Boolean);
}

async function removePhone(device) {
  if (!await ask({ title: `${device.name} entfernen?`, ok: 'Entfernen', danger: true, text: 'Das Gerät hat danach keinen Zugriff mehr. Bereits gesendete Belege bleiben auf deinem Mac.' })) return;
  await shell('phone_remove', { id: device.id });
  loadPhone();
}

async function renewPhone() {
  if (!await ask({ title: 'Zertifikat erneuern?', ok: 'Erneuern', text: 'Lösche danach auf dem iPhone unter Einstellungen, Allgemein, VPN und Geräteverwaltung das alte DocZilla-Profil und installiere das neue.' })) return;
  await shell('phone_renew');
  await loadPhone();
  setupPhone();
}

function qr({ width, dots }) {
  const edge = 4, scale = 6, side = (width + edge * 2) * scale;
  const canvas = h('canvas.qr', { width: side, height: side, ariaLabel: 'QR-Code zum Koppeln' }), g = canvas.getContext('2d');
  g.fillStyle = '#fff'; g.fillRect(0, 0, side, side); g.fillStyle = '#000';
  dots.forEach((on, i) => { if (on) g.fillRect((i % width + edge) * scale, (Math.floor(i / width) + edge) * scale, scale, scale); });
  return canvas;
}

function setupPhone() {
  let step = 0, clock;
  const known = status.devices.length, before = document.activeElement;
  const body = h('div.phonestep'), back = h('button.btn', { onclick: () => show(step - 1) }, 'Zurück'), cancel = h('button.btn', { onclick: () => close() }, 'Abbrechen'), next = h('button.btn.main', { onclick: () => (step < 2 ? show(step + 1) : close()) });
  const box = h('div.veil', h('div.dialog.phonedialog', { role: 'dialog', ariaModal: 'true', ariaLabel: 'iPhone koppeln', onkeydown: (e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } } }, body, h('div.actions', cancel, back, next)));
  const close = () => { clearInterval(clock); box.remove(); shell('phone_pair_end'); before?.focus?.(); };
  const list = (...lines) => h('ol', lines.map((line) => h('li', line)));
  const steps = [
    () => [h('h2', 'Schritt 1 von 3: Zertifikat aufs iPhone bringen'), h('p', 'Damit verschlüsselt das iPhone die Verbindung zu deinem Mac. Es gilt nur für diesen Mac in deinem Netz.'),
      h('div.line', h('button.btn.main', { onclick: () => shell('phone_profile', { airdrop: true }) }, icon('broadcast'), 'Per AirDrop senden …'), h('button.btn', { onclick: () => shell('phone_profile', { airdrop: false }) }, 'Im Finder zeigen')),
      list('Nimm die Datei auf dem iPhone an.', 'Öffne dort die Einstellungen und tippe oben auf „Profil geladen“.', 'Tippe auf „Installieren“. Dass das Profil nicht überprüft ist, ist hier richtig, denn es stammt von deinem eigenen Mac.')],
    () => [h('h2', 'Schritt 2 von 3: Dem Zertifikat vertrauen'), list('Öffne auf dem iPhone Einstellungen, Allgemein, Info.', 'Tippe ganz unten auf „Zertifikatsvertrauenseinstellungen“.', 'Schalte „DocZilla“ ein und bestätige.'),
      h('p', 'Ohne diesen Schritt lässt Safari die Kamera nicht zu und warnt vor der Seite.')],
    () => {
      const place = h('div.pairplace', h('p', 'Code wird erstellt …'));
      const fetchCode = async () => {
        clearInterval(clock);
        const pair = await shell('phone_pair').catch(() => null);
        if (!pair) return place.replaceChildren(h('p', 'Es ließ sich kein Code erstellen.'));
        const until = Date.now() + 600e3, rest = h('p.num');
        const tick = () => {
          const left = Math.max(0, Math.round((until - Date.now()) / 1000));
          rest.textContent = `Gilt noch ${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')} Minuten, für ein Gerät.`;
          if (!left) { clearInterval(clock); place.replaceChildren(h('p', 'Der Code ist abgelaufen.'), h('button.btn', { onclick: fetchCode }, 'Neuen Code zeigen')); }
        };
        place.replaceChildren(qr(pair), h('div', h('p', 'Oder im Browser öffnen:'), h('strong.num.pick', pair.url), h('p', 'und diesen Code eingeben:'), h('strong.num.paircode', pair.code), rest));
        tick(); clock = setInterval(tick, 1000);
      };
      fetchCode();
      return [h('h2', 'Schritt 3 von 3: Koppeln'), h('p', 'Das iPhone muss im selben WLAN sein. Öffne dort die Kamera, richte sie auf den Code und tippe auf den Link. macOS fragt eventuell, ob DocZilla eingehende Verbindungen annehmen darf. Erlaube das.'), place];
    },
  ];
  const show = (n) => { step = n; clearInterval(clock); body.replaceChildren(...steps[n]()); back.hidden = n === 0; cancel.hidden = n === 2; next.textContent = n < 2 ? 'Weiter' : 'Schließen'; next.focus(); };
  document.body.append(box);
  show(0);
  const watch = setInterval(() => { if (!box.isConnected) return clearInterval(watch); if (status.devices.length > known) { clearInterval(watch); close(); } }, 500);
}
