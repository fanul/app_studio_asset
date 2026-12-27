// Localization. Every visible string comes from a key; sentences are never assembled
// from fragments in code, only filled in through named {placeholders}.

let dictionary = {};
let fallback = {};
let current = 'en';
const missing = new Set();

export const LANGUAGES = [
  { code: 'en', name: 'English' },
  { code: 'id', name: 'Bahasa Indonesia' },
];

async function fetchDictionary(lang) {
  const response = await fetch(`/ui/i18n/${lang}.json`);
  if (!response.ok) throw new Error(`missing dictionary ${lang}`);
  return response.json();
}

export async function setLanguage(lang) {
  if (!LANGUAGES.some((l) => l.code === lang)) lang = 'en';
  if (!Object.keys(fallback).length) fallback = await fetchDictionary('en');
  dictionary = lang === 'en' ? fallback : await fetchDictionary(lang);
  current = lang;
  document.documentElement.lang = lang;
  try { localStorage.setItem('asset-studio.lang', lang); } catch { /* storage may be unavailable */ }
  apply(document);
}

export function language() {
  return current;
}

export function preferredLanguage() {
  try {
    const stored = localStorage.getItem('asset-studio.lang');
    if (stored) return stored;
  } catch { /* ignore */ }
  return (navigator.language || 'en').toLowerCase().startsWith('id') ? 'id' : 'en';
}

export function has(key) {
  return key in dictionary || key in fallback;
}

export function t(key, params) {
  let text = dictionary[key] ?? fallback[key];
  if (text === undefined) {
    if (!missing.has(key)) { missing.add(key); console.warn(`i18n: missing key ${key}`); }
    text = key;
  }
  if (params) for (const [name, value] of Object.entries(params)) text = text.replaceAll(`{${name}}`, String(value));
  return text;
}

/** Translate a key if it exists, otherwise show the raw value (for user-defined ids). */
export function tOr(key, raw) {
  return has(key) ? t(key) : raw;
}

/** Fill static markup: data-i18n, data-i18n-aria-label, data-i18n-title, data-i18n-placeholder. */
export function apply(root) {
  for (const el of root.querySelectorAll('[data-i18n]')) el.textContent = t(el.dataset.i18n);
  for (const el of root.querySelectorAll('[data-i18n-aria-label]')) el.setAttribute('aria-label', t(el.dataset.i18nAriaLabel));
  for (const el of root.querySelectorAll('[data-i18n-title]')) el.setAttribute('title', t(el.dataset.i18nTitle));
  for (const el of root.querySelectorAll('[data-i18n-placeholder]')) el.setAttribute('placeholder', t(el.dataset.i18nPlaceholder));
}
