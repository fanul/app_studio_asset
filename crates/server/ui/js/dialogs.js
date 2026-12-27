// Toasts and modal dialogs. Dialogs are native <dialog>: focus is trapped and Escape closes.

import { h, $ } from './dom.js';
import { icon } from './icons.js';
import { t } from './i18n.js';

/** A short status message. `kind`: 'info' | 'success' | 'error'. */
export function toast(message, kind = 'info') {
  const iconName = { info: 'info', success: 'check', error: 'error' }[kind];
  const el = h('div', { class: `toast toast-${kind}`, role: kind === 'error' ? 'alert' : null }, icon(iconName, 18), h('span', { text: message }));
  $('#toasts').append(el);
  setTimeout(() => el.remove(), kind === 'error' ? 9000 : 4500);
}

/** Shows an API or network error with its stable code and correlation id. */
export function toastError(error) {
  const reference = error.correlationId ? ` (${t('error.reference', { id: error.correlationId.slice(0, 8) })})` : '';
  const known = error.code && t(`error.${error.code}`) !== `error.${error.code}`;
  toast(`${known ? t(`error.${error.code}`) : t('error.generic')}: ${error.message}${reference}`, 'error');
}

/**
 * Opens a modal. `actions`: [{ label, kind: 'primary' | 'danger' | 'ghost', value }].
 * Resolves with the chosen action's value, or null when dismissed.
 */
export function openDialog({ title, content, actions = [], wide = false }) {
  return new Promise((resolve) => {
    let result = null;
    const dialog = h('dialog', { class: wide ? 'dialog dialog-wide' : 'dialog', 'aria-labelledby': 'dialog-title' });
    const close = (value) => { result = value; dialog.close(); };
    dialog.append(
      h('div', { class: 'dialog-head' },
        h('h2', { id: 'dialog-title', text: title }),
        h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('common.close'), onClick: () => close(null) }, icon('x'))),
      h('div', { class: 'dialog-body' }, content),
      h('div', { class: 'dialog-actions' },
        actions.map((action) => h('button', { class: `btn btn-${action.kind || 'ghost'}`, type: 'button', onClick: () => close(action.value), text: action.label }))),
    );
    dialog.addEventListener('close', () => { dialog.remove(); resolve(result); });
    document.body.append(dialog);
    dialog.showModal();
  });
}

export async function confirmDialog({ title, body, confirmLabel, danger = false }) {
  const value = await openDialog({
    title,
    content: h('p', { text: body }),
    actions: [
      { label: t('common.cancel'), kind: 'ghost', value: false },
      { label: confirmLabel, kind: danger ? 'danger' : 'primary', value: true },
    ],
  });
  return value === true;
}
