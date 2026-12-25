import { h, plural, toast } from './dom.js';
import { api, layout, on, S, shell } from './store.js';
import * as act from './actions.js';
import { checkUpdate, chooseUpdateDir, installUpdate } from './update.js';
import { connectMail, disconnectMail, mailbox } from './mailbox.js';
import { reviewSuggestions } from './suggest.js';
import { taxExport } from './tax.js';
import { deleteField, editField, FIELD_KINDS } from './facts.js';
import { typeSettings, watchTypes } from './types.js';
import { loadPhone, phoneSettings } from './phone.js';
import { archiveOff, chooseArchive, setupArchive, showHistory } from './filing.js';

export function settingsView() {
  const form = h('div.form');
  const setting = (title, text, control) => h('div.setting', h('strong', title), h('p', text), h('div.ctl', control));
  let notices = null;
  const loadNotices = async () => { notices = await shell('remind_status'); if (form.isConnected) draw(); };
  const noticeText = () => ({ fehlt: 'In dieser Umgebung sind Mitteilungen nicht verfügbar.', abgelehnt: 'macOS blockiert Mitteilungen von DocZilla. Du kannst sie in den Systemeinstellungen erlauben.', offen: 'macOS fragt bei der ersten Frist, ob DocZilla Mitteilungen zeigen darf.' }[notices] || 'Um 9 Uhr, zusätzlich immer am Tag der Frist. Auch wenn DocZilla nicht läuft.');
  const draw = () => form.replaceChildren(...[
    h('h2', { style: { 'margin-top': 0 } }, 'Darstellung'),
    setting('Farbschema', 'Automatisch folgt der Einstellung von macOS.', h('select', { onchange: (e) => act.setTheme(e.target.value) }, [['auto', 'Automatisch'], ['light', 'Hell'], ['dark', 'Dunkel']].map(([v, t]) => h('option', { value: v, selected: layout.theme === v }, t)))),
    setting('Symbol in der Menüleiste', 'Öffnet DocZilla, die Suche und die Einstellungen von oben rechts am Bildschirm.', h('input', { type: 'checkbox', ariaLabel: 'Symbol in der Menüleiste', checked: S.data.settings.menubar !== false, onchange: (e) => shell('tray_visible', { visible: e.target.checked }) })),
    h('h2', 'Speicherorte'),
    ...S.data.sources.filter((s) => !s.mailbox).map((s) => setting(s.name, `${s.path}, ${plural(s.count, 'Datei', 'Dateien')}${s.offline ? ', nicht erreichbar' : ''}`, h('button.btn', { onclick: () => api('source_remove', { id: s.id }) }, 'Entfernen'))),
    setting('Weiterer Ordner', 'DocZilla liest den Ordner samt Unterordnern und beobachtet Änderungen.', h('button.btn', { onclick: act.addSource }, 'Hinzufügen …')),
    setting('Apple Mail', !mailbox() ? 'Zeigt E-Mails mit Anhang oder Rechnung direkt aus deinem Postfach. DocZilla liest nur und ändert dort nichts.' : mailbox().offline ? 'macOS verweigert gerade den Zugriff auf das Postfach.' : `Verbunden, ${plural(S.data.counts.mail, 'E-Mail', 'E-Mails')} mit Anhang oder Rechnung. DocZilla liest nur.`,
      [mailbox()?.offline && h('button.btn.main', { onclick: connectMail }, 'Zugriff erlauben …'), ' ', mailbox() ? h('button.btn', { onclick: disconnectMail }, 'Trennen …') : h('button.btn', { onclick: connectMail }, 'Verbinden …')]),
    ...typeSettings(),
    ...phoneSettings(setting),
    h('h2', 'Zuordnen und auswerten'),
    setting('Vorschläge', 'DocZilla lernt aus deiner bisherigen Ordnung und schlägt Kategorie und Tags vor. Nur auf diesem Mac, übernommen wird nichts von selbst.', h('button.btn', { onclick: reviewSuggestions }, 'Durchsehen …')),
    setting('Steuerjahr', 'Erstellt eine Übersicht als PDF oder sichert alle Belege eines Jahres als ZIP. Rechnungen erkennt DocZilla in Dateien und E-Mails, nur auf diesem Mac.', h('button.btn', { onclick: taxExport }, 'Steuerjahr auswerten …')),
    h('h2', 'Eigene Felder'),
    ...S.data.fields.map((f) => setting(f.name, `${FIELD_KINDS[f.kind][0]}, ${f.count ? `in ${plural(f.count, 'Datei', 'Dateien')} ausgefüllt` : 'noch nirgends ausgefüllt'}`, [h('button.btn', { onclick: () => editField(f) }, 'Umbenennen …'), ' ', h('button.btn', { onclick: () => deleteField(f) }, 'Löschen …')])),
    setting('Weiteres Feld', 'Zum Beispiel Vertragsnummer, Kündigungsfrist oder Garantie bis. Felder lassen sich in der Suche, beim Sortieren und in Regeln verwenden.', h('button.btn', { onclick: () => editField() }, 'Anlegen …')),
    h('h2', 'Fristen'),
    setting('Erinnern', noticeText(), [h('select', { ariaLabel: 'Erinnern', onchange: (e) => api('setting', { key: 'remind', value: JSON.parse(e.target.value) }) }, [[3, '3 Tage vorher'], [1, 'Am Tag davor'], [7, 'Eine Woche vorher'], [0, 'Nur am Tag selbst'], [false, 'Gar nicht']].map(([v, t]) => h('option', { value: JSON.stringify(v), selected: (S.data.settings.remind ?? 3) === v }, t)))]),
    notices === 'abgelehnt' && setting('Mitteilungen erlauben', 'Öffnet die Systemeinstellungen von macOS.', h('button.btn', { onclick: () => shell('open_notification_settings') }, 'Einstellungen öffnen')),
    notices && notices !== 'fehlt' && notices !== 'abgelehnt' && setting('Probe', 'Zeigt gleich eine Mitteilung.', h('button.btn', { onclick: async () => { if (!await shell('remind_test')) toast('macOS hat Mitteilungen von DocZilla nicht erlaubt.', { bad: true }); loadNotices(); } }, 'Mitteilung zeigen')),
    h('h2', 'Zentrale Ablage'),
    ...(S.data.archive ? [setting('Ablageordner', S.data.archive, h('button.btn', { onclick: chooseArchive }, 'Anderen Ordner wählen …')),
      setting('Verlauf', 'Zeigt jede verschobene Datei und legt sie auf Wunsch an ihren alten Ort zurück.', h('button.btn', { onclick: showHistory }, 'Verlauf zeigen')),
      setting('Ausschalten', 'Der Ordner und alle Dateien darin bleiben, wo sie sind.', h('button.btn', { onclick: archiveOff }, 'Ausschalten …'))]
      : [setting('Ausgeschaltet', 'Mit der Ablage kannst du ausgewählte Originale nach Vorschau und Bestätigung in einen gemeinsamen Ordner verschieben und wieder zurücklegen. Regeln können Dateien dafür vorschlagen, bewegen sie aber nie.', h('button.btn', { onclick: setupArchive }, 'Einschalten …'))]),
    S.data.ocr_available && h('h2', 'Suche'),
    S.data.ocr_available && setting('Texterkennung', 'Macht gescannte PDFs und Fotos von Belegen durchsuchbar, auch in E-Mail-Anhängen. Läuft vollständig auf deinem Mac, im Hintergrund.', h('input', { type: 'checkbox', ariaLabel: 'Texterkennung', checked: S.data.settings.ocr !== false, onchange: (e) => api('setting', { key: 'ocr', value: e.target.checked }) })),
    h('h2', 'Datenbank'),
    setting('Schnelle Prüfung', 'Prüft Aufbau, Zuordnungen, Regeln, Suchindex und ob alle Dateien noch da sind.', h('button.btn', { onclick: () => act.validate(false) }, 'Datenbank prüfen')),
    setting('Gründliche Prüfung', 'Liest zusätzlich jede Datei und erkennt, wenn sich ihr Inhalt unbemerkt verändert hat. Dauert bei vielen Dateien länger.', h('button.btn', { onclick: () => act.validate(true) }, 'Gründlich prüfen')),
    setting('Sicherung', 'Kopie der Datenbank mit allen Tags, Ordnern, Regeln und Notizen. Täglich entsteht zusätzlich eine automatische Sicherung.', h('button.btn', { onclick: () => act.saveAs('backup') }, 'Sichern unter …')),
    setting('Ort der Datenbank', S.data.data_dir, null),
    h('h2', 'Updates'),
    setting(S.update ? `Version ${S.update.version}` : 'Version', S.update?.update ? `Version ${S.update.update.version} liegt bereit.` : 'Installiert wird nur, wenn du es bestätigst.',
      S.update?.update ? h('button.btn.main', { onclick: installUpdate }, 'Installieren …') : h('button.btn', { onclick: () => checkUpdate() }, 'Nach Updates suchen')),
    setting('Automatisch suchen', 'Kurz nach dem Start und danach alle sechs Stunden.', h('input', { type: 'checkbox', ariaLabel: 'Automatisch nach Updates suchen', checked: S.data.settings.update_auto !== false, onchange: (e) => api('setting', { key: 'update_auto', value: e.target.checked }) })),
    S.update?.repo && setting('Updates von GitHub', S.data.settings.update_github === false ? 'Ausgeschaltet. DocZilla sucht nur im Update-Ordner.' : S.update.github_error || `Verbunden mit ${S.update.repo}. Übertragen wird nur die Anfrage nach der neuesten Version.`,
      h('input', { type: 'checkbox', ariaLabel: 'Updates von GitHub', checked: S.data.settings.update_github !== false, onchange: async (e) => { await api('setting', { key: 'update_github', value: e.target.checked }); S.data.settings.update_github = e.target.checked; await checkUpdate(true); } })),
    setting('Update-Ordner', S.update?.dir || 'Noch nicht festgelegt', h('button.btn', { onclick: chooseUpdateDir }, 'Ordner wählen …')),
    h('h2', 'Originaldateien'),
    h('p.soft', { style: { 'max-width': '65ch' } }, 'DocZilla liest Originale nur. Verschoben wird eine Datei ausschließlich, wenn du sie auswählst und das Verschieben bestätigst. Regeln, Tags und Ordner bewegen nie etwas auf der Festplatte.')].filter(Boolean));
  draw();
  loadNotices();
  loadPhone();
  watchTypes(() => form.isConnected, draw);
  on('phone', () => form.isConnected && draw());
  on('data', () => form.isConnected && draw());
  on('update', () => form.isConnected && draw());
  if (!S.update) checkUpdate(true);
  return { node: h('div.view', h('div.scroll', form)) };
}
