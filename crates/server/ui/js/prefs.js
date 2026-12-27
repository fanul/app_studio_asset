// Display preferences. They describe how this person likes to look at the stage, not
// the asset, so they live in the browser and never reach a manifest.

const KEY = 'asset-studio.prefs';

/** Stage colours: the backdrop, the disc behind the figure, the pedestal, and the text on top. */
export const STAGES = {
  kunyit: { bg: '#F2C230', tint: '#F8DD86', pedestal: '#EBCF7C', ink: '#231D12' },
  langit: { bg: '#8FCBEA', tint: '#BFE3F5', pedestal: '#C9E2F0', ink: '#12202B' },
  daun: { bg: '#8FCB9B', tint: '#BCE3C3', pedestal: '#C6E0CB', ink: '#12241A' },
  jambu: { bg: '#F2A9B8', tint: '#F8CDD6', pedestal: '#F1CBD3', ink: '#2B1218' },
  pasir: { bg: '#E6D8BC', tint: '#F1E8D5', pedestal: '#E4D8BF', ink: '#231D12' },
  malam: { bg: '#2B2D42', tint: '#3D4160', pedestal: '#4C5074', ink: '#F7F3E8' },
};

export const OPTIONS = {
  shape: ['3d', 'paper', 'both', 'board'],
  stage: Object.keys(STAGES),
  material: ['cloth', 'clay', 'vinyl', 'toon'],
  outline: ['sticker', 'parts', 'none'],
  quality: ['low', 'auto', 'high'],
};

const DEFAULTS = { shape: '3d', stage: 'kunyit', material: 'cloth', outline: 'sticker', quality: 'auto', sound: true, lastAsset: '' };

function read() {
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) || '{}');
    const prefs = { ...DEFAULTS };
    for (const [key, value] of Object.entries(stored)) {
      // Only known keys with known values: a stale or edited entry falls back to the default.
      if (key in OPTIONS ? OPTIONS[key].includes(value) : key in DEFAULTS && typeof value === typeof DEFAULTS[key]) prefs[key] = value;
    }
    return prefs;
  } catch { return { ...DEFAULTS }; }
}

export const prefs = read();

export function setPref(key, value) {
  prefs[key] = value;
  try { localStorage.setItem(KEY, JSON.stringify(prefs)); } catch { /* storage may be unavailable */ }
}
