// Updates: suchen, melden, auf Knopfdruck installieren.
import { ask, toast } from './dom.js';
import { fire, S, shell } from './store.js';

/** quiet: Suche im Hintergrund, meldet nur eine neue Version. */
export async function checkUpdate(quiet = false) {
  let result;
  try { result = quiet ? await window.__TAURI__.core.invoke('update_check') : await shell('update_check'); } catch { return; }
  const before = S.update?.update?.version, found = result.update;
  S.update = result;
  fire('status'); fire('update');
  if (found && (!quiet || found.version !== before)) toast(`DocZilla ${found.version} ist da.`, { action: 'Ansehen', run: installUpdate });
  else if (!quiet) result.github_error ? toast(result.github_error, { bad: true }) : toast(result.dir || result.repo ? `DocZilla ${result.version} ist aktuell.` : 'Es ist noch kein Update-Ordner festgelegt. Du findest ihn in den Einstellungen.');
}
export async function installUpdate() {
  const { update, version, installable, github } = S.update;
  if (!installable) return toast('Updates gehen nur, wenn DocZilla als App gestartet wurde.', { bad: true });
  const ok = await ask({ title: `DocZilla ${update.version} installieren?`, ok: 'Installieren und neu starten',
    text: `${update.notes ? `${update.notes.trim()}\n\n` : ''}Du nutzt Version ${version}. Vor dem Update wird deine Datenbank gesichert. Deine Dateien sind davon nicht betroffen.` });
  if (!ok) return;
  toast(github ? 'Das Update wird von GitHub geladen, geprüft und installiert.' : 'Das Update wird geprüft und installiert.');
  await shell('update_install', { version: update.version });
}
export async function chooseUpdateDir() { if (await shell('choose_update_dir')) await checkUpdate(); }

/** Kurz nach dem Start und danach alle sechs Stunden, wenn die automatische Suche an ist. */
export function watchUpdates() {
  const look = () => { if (S.data.settings.update_auto !== false) checkUpdate(true); };
  setTimeout(look, 4000);
  setInterval(look, 6 * 3600e3);
}
