// Gemeinsamer Zustand und Verbindung zum Rust-Kern.
import { toast } from './dom.js';

const { invoke } = window.__TAURI__.core;
export const listen = window.__TAURI__.event.listen;

/** Befehl an den Kern. Fehler erscheinen als Meldung, außer der Aufrufer behandelt sie. */
export async function api(command, args = {}) {
  try { return await invoke('api', { command, args }); } catch (error) { toast(String(error), { bad: true }); throw error; }
}
export async function shell(command, args = {}) {
  try { return await invoke(command, args); } catch (error) { toast(String(error), { bad: true }); throw error; }
}
export const url = (path) => `doc://localhost/${path}`;

export const S = {
  data: null, // Kategorien, Tags, Ordner, Regeln ... aus dem Kern
  query: { scope: 'all', id: null, text: '', kinds: [], categories: [], tags: [], days: null, senders: [], day_from: null, day_to: null, sort: 'modified', desc: true },
  selection: new Set(),
  current: null, // Datei, deren Eigenschaften gezeigt werden
  progress: null,
  report: null,
};

const saved = JSON.parse(localStorage.getItem('layout') || '{}');
export const layout = { side: 'files', sidebar: true, inspector: true, panel: false, panelTab: 'problems', gallery: false, theme: 'auto', closed: {}, sizes: {}, tabs: [], ...saved };
export const saveLayout = () => localStorage.setItem('layout', JSON.stringify(layout));

export const byId = (list, id) => S.data?.[list].find((entry) => entry.id === id);
export const categoryColor = (id) => byId('categories', id)?.color;

const hooks = {};
export const on = (name, work) => (hooks[name] ||= []).push(work);
export const fire = (name, ...args) => (hooks[name] || []).forEach((work) => work(...args));
