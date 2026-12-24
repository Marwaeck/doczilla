// Gegenüberstellung auf der Startseite: Dokumente nach Kategorie, Tag oder Jahr ordnen
const knoepfe = document.querySelectorAll('[data-zeige]');
for (const knopf of knoepfe) {
  knopf.addEventListener('click', () => {
    for (const k of knoepfe) k.setAttribute('aria-pressed', String(k === knopf));
    for (const o of document.querySelectorAll('[data-ordnung]')) o.hidden = o.dataset.ordnung !== knopf.dataset.zeige;
  });
}
