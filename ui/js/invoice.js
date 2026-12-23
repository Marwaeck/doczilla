// Rechnungsdaten in den Eigenschaften: zeigen, was ausgelesen wurde, und von Hand berichtigen.
// Absender und Datum gelten für jedes Dokument und stehen in facts.js.
import { h, isoDay, money, toast, tool } from './dom.js';
import { api } from './store.js';
import * as act from './actions.js';

/** "1.234,56" oder "1234.56" -> Cent, null ohne Eingabe, NaN bei Unsinn */
export function cents(text) {
  let plain = text.replace(/[€\s\u00a0']/g, '');
  if (!plain) return null;
  if (plain.includes(',')) plain = plain.replaceAll('.', '').replace(',', '.');
  else if (/^-?\d{1,3}(\.\d{3})+$/.test(plain)) plain = plain.replaceAll('.', '');
  return /^-?\d+(\.\d{1,2})?$/.test(plain) ? Math.round(Number(plain) * 100) : NaN;
}

export function invoiceBlock(item) {
  const bill = item.invoice, root = h('div.prop.bill');
  const show = () => root.replaceChildren(...[
    h('h3', 'Rechnung', tool('edit', bill ? 'Rechnungsdaten ändern' : 'Rechnungsdaten eintragen', edit)),
    bill ? h('dl', [['Betrag', bill.cents == null ? null : money(bill.cents, bill.currency)], ['Nummer', bill.number], ...(item.day_from === 'mail' && bill.date && bill.date !== item.day ? [['Rechnung vom', isoDay(bill.date)]] : [])].flatMap(([name, value]) => [h('dt', name), value ? h('dd', value) : h('dd.faint', 'nicht erkannt')]))
      : h('span.soft', item.invoice_manual ? 'Von dir als „keine Rechnung“ markiert' : 'Nicht erkannt'),
    bill?.payable && !item.due ? h('p.note', `Zahlbar bis ${isoDay(bill.payable)}. `, h('button.linkish', { onclick: () => act.assign([item.id], { due: bill.payable }, `Frist ${isoDay(bill.payable)}`) }, 'Als Frist setzen')) : null,
    bill && !item.invoice_manual ? h('p.note', 'Automatisch ausgelesen') : null,
    item.invoice_manual ? h('p.note', h('button.linkish', { onclick: () => api('invoice_reset', { id: item.id }) }, 'Wieder automatisch auslesen')) : null].filter(Boolean));
  const edit = () => {
    const field = (label, value, extra) => { const input = h('input', { type: 'text', value: value || '', ariaLabel: label, ...extra }); return [h('label.billfield', h('span', label), input), input]; };
    const [a, amount] = field('Betrag', bill?.cents == null ? '' : money(bill.cents, ''), { inputMode: 'decimal', placeholder: '0,00' });
    const [b, currency] = field('Währung', bill?.currency || 'EUR', { maxLength: 3 });
    const [e, code] = field('Nummer', bill?.number);
    const save = async (invoice) => { document.activeElement?.blur?.(); await api('invoice_save', { id: item.id, invoice }); };
    const submit = () => {
      const value = cents(amount.value);
      if (Number.isNaN(value)) { amount.focus(); return toast('Den Betrag bitte so eingeben: 1.234,56', { bad: true }); }
      save({ cents: value, currency: value == null ? null : currency.value, sender: bill?.sender ?? null, date: bill?.date ?? null, number: code.value, payable: bill?.payable ?? null }).catch(() => {});
    };
    root.replaceChildren(h('h3', 'Rechnung'), a, b, e, h('div.btnrow', h('button.btn.main.slim', { onclick: submit }, 'Übernehmen'), h('button.btn.slim', { onclick: show }, 'Abbrechen'), bill && h('button.linkish', { onclick: () => save({}).catch(() => {}) }, 'Keine Rechnung')));
    root.onkeydown = (event) => { if (event.target.tagName !== 'INPUT') return; if (event.key === 'Enter') submit(); if (event.key === 'Escape') show(); };
    amount.focus();
  };
  show();
  return root;
}
