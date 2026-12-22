import { h, plural } from './dom.js';
import { api, layout, on, S, shell } from './store.js';
import * as act from './actions.js';

export function settingsView() {
  const form = h('div.form');
  const setting = (title, text, control) => h('div.setting', h('strong', title), h('p', text), h('div.ctl', control));
  const draw = () => form.replaceChildren(...[
    h('h2', { style: { 'margin-top': 0 } }, 'Darstellung'),
    setting('Farbschema', 'Automatisch folgt der Einstellung von macOS.', h('select', { onchange: (e) => act.setTheme(e.target.value) }, [['auto', 'Automatisch'], ['light', 'Hell'], ['dark', 'Dunkel']].map(([v, t]) => h('option', { value: v, selected: layout.theme === v }, t)))),
    h('h2', 'Speicherorte'),
    ...S.data.sources.map((s) => setting(s.name, `${s.path}, ${plural(s.count, 'Datei', 'Dateien')}${s.offline ? ', nicht erreichbar' : ''}`, h('button.btn', { onclick: () => api('source_remove', { id: s.id }) }, 'Entfernen'))),
    setting('Weiterer Ordner', 'DocZilla liest den Ordner samt Unterordnern und beobachtet Änderungen.', h('button.btn', { onclick: act.addSource }, 'Hinzufügen …')),
    S.data.ocr_available && h('h2', 'Suche'),
    S.data.ocr_available && setting('Texterkennung', 'Macht gescannte PDFs und Fotos von Belegen durchsuchbar, auch in E-Mail-Anhängen. Läuft vollständig auf deinem Mac, im Hintergrund.', h('input', { type: 'checkbox', ariaLabel: 'Texterkennung', checked: S.data.settings.ocr !== false, onchange: (e) => api('setting', { key: 'ocr', value: e.target.checked }) })),
    h('h2', 'Datenbank'),
    setting('Schnelle Prüfung', 'Prüft Aufbau, Zuordnungen, Regeln, Suchindex und ob alle Dateien noch da sind.', h('button.btn', { onclick: () => act.validate(false) }, 'Datenbank prüfen')),
    setting('Gründliche Prüfung', 'Liest zusätzlich jede Datei und erkennt, wenn sich ihr Inhalt unbemerkt verändert hat. Dauert bei vielen Dateien länger.', h('button.btn', { onclick: () => act.validate(true) }, 'Gründlich prüfen')),
    setting('Sicherung', 'Kopie der Datenbank mit allen Tags, Ordnern, Regeln und Notizen. Täglich entsteht zusätzlich eine automatische Sicherung.', h('button.btn', { onclick: () => act.saveAs('backup') }, 'Sichern unter …')),
    setting('Ort der Datenbank', S.data.data_dir, null),
    h('h2', 'Originaldateien'),
    h('p.soft', { style: { 'max-width': '65ch' } }, 'DocZilla liest Originale nur. Verschoben wird eine Datei ausschließlich über „Original verschieben …“ im Kontextmenü, und erst nach deiner Bestätigung.')].filter(Boolean));
  draw();
  on('data', () => form.isConnected && draw());
  return { node: h('div.view', h('div.scroll', form)) };
}
