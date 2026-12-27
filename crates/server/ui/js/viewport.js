// The stage area of the figure editor: mounts the 3D stage, draws what floats on top of
// it (asset title, view presets, the Display menu) and keeps all of it in step with the
// active asset and the display preferences.

import { h, add, clear, $ } from './dom.js';
import { icon } from './icons.js';
import { t, language, LANGUAGES, setLanguage } from './i18n.js';
import { api } from './api.js';
import { state, on, emit, run, assetDoc } from './store.js';
import { Stage3D, captureViews, webglAvailable } from './studio.js';
import { prefs, setPref, STAGES, OPTIONS } from './prefs.js';
import { wardrobe, lookOf, subjectOf } from './wardrobe.js';
import { play } from './sound.js';

const ANGLES = ['front', 'three_quarter', 'side', 'back', 'top', 'face'];
let stage = null;
let menuOpen = false;

/** What the stage shows for the active asset: a figure, a 3D model, or the reference board. */
function shapeFor(asset) {
  if (!asset) return '3d';
  if (!stage || !subjectOf(asset)) return 'board';
  if (asset.type === 'character') return prefs.shape;
  // The paper cut-out and the pair are figure views; a model is shown in 3D or on the board.
  return prefs.shape === 'board' ? 'board' : '3d';
}

function syncShell() {
  const shell = $('#shell');
  const shape = shapeFor(state.asset);
  const changed = state.shape !== shape;
  state.shape = shape;
  shell.dataset.shape = shape;
  shell.dataset.stage = prefs.stage;
  shell.dataset.empty = String(!state.asset);
  const colors = STAGES[prefs.stage];
  for (const [key, value] of Object.entries(colors)) shell.style.setProperty(`--stage-${key}`, value);
  if (changed) emit('shape');
}

function syncStage() {
  if (!stage) return;
  const subject = state.mode === 'assets' && state.shape !== 'board' ? subjectOf(state.asset) : null;
  stage.setStage(STAGES[prefs.stage]);
  stage.setStyle({ shape: state.shape === 'board' ? '3d' : state.shape, material: prefs.material, outline: prefs.outline, quality: prefs.quality });
  stage.setPlaying(state.motionPlaying);
  stage.setSubject(subject, wardrobe.catalog);
}

function statusLine(asset) {
  if (state.saveState === 'error') return t('status.error');
  if (asset.version === 0) return t('title.never_saved');
  return state.unsaved ? t('title.unsaved', { version: asset.version }) : t('title.saved', { version: asset.version });
}

function choice(group, value, current, onPick) {
  return h('button', { class: 'seg-item', type: 'button', 'aria-pressed': String(value === current), onClick: () => onPick(value) }, t(`display.${group}.${value}`));
}

function displayMenu() {
  const set = (key) => (value) => { setPref(key, value); play('tab'); emit('prefs'); };
  const character = state.asset?.type === 'character' || !state.asset;
  const shown = !state.asset || !!subjectOf(state.asset);
  const options = (key) => (key === 'shape' && !character ? ['3d', 'board'] : OPTIONS[key]);
  const current = (key) => (key === 'shape' && !character ? state.shape : prefs[key]);
  const section = (key, columns) => h('fieldset', { class: 'menu-group' }, h('legend', { text: t(`display.${key}.title`) }),
    h('div', { class: 'seg seg-grid', style: { '--columns': String(columns) } }, options(key).map((value) => choice(key, value, current(key), set(key)))));
  const languageSelect = h('select', { id: 'display-language', onChange: async () => { await setLanguage(languageSelect.value, { remember: true }); emit('lang'); } },
    LANGUAGES.map((entry) => h('option', { value: entry.code, text: entry.name, selected: entry.code === language() })));
  return h('div', { class: 'display-menu', id: 'display-menu', role: 'dialog', 'aria-label': t('display.title') },
    shown && stage ? [section('shape', 2), section('stage', 3), section('material', 2), section('outline', 3), section('quality', 3)] : null,
    h('fieldset', { class: 'menu-group' }, h('legend', { text: t('display.other') }),
      h('div', { class: 'field' }, h('label', { for: 'display-language', text: t('header.language') }), languageSelect)));
}

function renderOverlay() {
  const root = clear($('#stage-overlay'));
  if (state.mode !== 'assets') return;
  const asset = state.asset;
  const figure = state.shape !== 'board';
  const look = figure ? lookOf(asset) : null;

  if (!asset) {
    add(root, h('div', { class: 'stage-empty' },
      h('h1', { text: t('studio.empty') }), h('p', { text: t(stage ? 'studio.empty_body' : 'studio.no_webgl') }),
      h('div', { class: 'btn-row' },
        h('button', { class: 'btn btn-primary', type: 'button', onClick: () => run('character.new') }, icon('plus', 18), h('span', { text: t('library.new_character') })),
        h('button', { class: 'btn btn-light', type: 'button', onClick: () => run('look.random') }, icon('dice', 18), h('span', { text: t('header.randomize') })))));
  } else if (figure) {
    add(root, h('div', { class: 'stage-title' },
      h('h1', { text: asset.name }),
      h('p', { id: 'stage-status', text: statusLine(asset) })));
  }

  const controls = h('div', { class: 'stage-controls' });
  if (figure && asset) {
    // A model has no face: its sixth view is simply a closer look.
    add(controls, h('div', { class: 'seg seg-grid views', role: 'group', 'aria-label': t('studio.views'), style: { '--columns': '3' } },
      ANGLES.map((angle) => h('button', { class: 'seg-item', type: 'button', 'aria-pressed': String(state.angle === angle), onClick: () => run('angle.set', angle) }, t(angle === 'face' && !look ? 'angle.close' : `angle.${angle}`)))));
  }
  const row = h('div', { class: 'stage-row' });
  if (look?.motion) {
    const label = t(state.motionPlaying ? 'motion.pause' : 'motion.play');
    add(row, h('button', { class: 'btn btn-light btn-icon', type: 'button', 'aria-label': label, title: label, onClick: () => run('motion.toggle') }, icon(state.motionPlaying ? 'pause' : 'play', 18)));
  }
  add(row, h('button', { class: `btn btn-light${menuOpen ? ' is-on' : ''}`, type: 'button', id: 'display-toggle', 'aria-expanded': String(menuOpen), 'aria-controls': 'display-menu', onClick: () => run('display.toggle') }, icon('sliders', 18), h('span', { text: t('display.title') })));
  add(controls, row);
  add(root, menuOpen ? displayMenu() : null, controls);
}

function mount() {
  const studio = clear($('#studio'));
  const disc = h('div', { class: 'stage-disc', 'aria-hidden': 'true' });
  const host = h('div', { class: 'stage-host', tabindex: '0', role: 'img', 'aria-label': t('studio.label') });
  add(studio, disc, host);
  if (!webglAvailable()) return;
  try {
    stage = new Stage3D(host, { onAngle: (angle) => { if (state.angle !== angle) { state.angle = angle; renderOverlay(); } } });
  } catch (error) {
    console.error(error);
    stage = null;
    return;
  }
  host.addEventListener('keydown', (event) => {
    const step = { ArrowLeft: [-12, 0], ArrowRight: [12, 0], ArrowUp: [0, 8], ArrowDown: [0, -8] }[event.key];
    if (step) { event.preventDefault(); event.stopPropagation(); stage.nudge(...step); }
  });
}

/** Renders the six reference views from the figure or model and stores them on the asset. */
export async function captureReference() {
  const asset = state.asset;
  const subject = subjectOf(asset);
  // A locked "images" component means the reference images are the user's own: keep them.
  if (!subject || !webglAvailable() || asset.locks.includes('images')) return;
  const shots = await captureViews(subject, wardrobe.catalog, state.meta.views);
  const images = [];
  for (const shot of shots) {
    const file = await api.upload(new File([shot.blob], `${asset.slug || 'figure'}-${shot.view}.png`, { type: 'image/png' }));
    images.push({ view: shot.view, file });
  }
  if (!images.length || state.asset?.id !== asset.id) return;
  assetDoc.amend((draft) => {
    draft.reference_images = images;
    draft.thumbnail = (images.find((image) => image.view === 'three_quarter') || images[0]).file;
  });
  await assetDoc.flush();
}

export const viewportActions = {
  'angle.set': (angle) => {
    state.angle = angle;
    if (state.meta.views.includes(angle)) state.view = angle;
    stage?.setAngle(angle);
    play('tab');
    renderOverlay();
  },
  'display.toggle': () => { menuOpen = !menuOpen; renderOverlay(); if (menuOpen) $('#display-menu .seg-item, #display-menu select')?.focus(); },
  'display.close': () => { if (!menuOpen) return false; menuOpen = false; renderOverlay(); $('#display-toggle')?.focus(); return true; },
  'stage.zoom': (factor) => stage?.nudge(0, 0, factor),
};

export function initViewport() {
  mount();
  const sync = () => { syncShell(); syncStage(); renderOverlay(); };
  on(['asset', 'mode', 'prefs', 'lang'], sync);
  // A carried item may have changed shape, or the library may have just loaded it.
  on('assets', () => { if (state.asset?.attachments?.length) syncStage(); });
  on('view', () => { stage?.setPlaying(state.motionPlaying); renderOverlay(); });
  on('status', () => { const line = $('#stage-status'); if (line && state.asset) line.textContent = statusLine(state.asset); });
  document.addEventListener('pointerdown', (event) => {
    if (menuOpen && !event.target.closest('#display-menu, #display-toggle')) { menuOpen = false; renderOverlay(); }
  });
  sync();
}
