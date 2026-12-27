// Composition root of the UI: boots the modules, renders the header, rail and key
// hints, and registers the commands of the action layer.

import { h, clear, $, add } from './dom.js';
import { icon } from './icons.js';
import { t, has, setLanguage, preferredLanguage, apply } from './i18n.js';
import { api } from './api.js';
import { state, on, emit, run, register, assetDoc, activeDoc, edit, openAsset, applySaved, refreshLibrary, refreshHistory, refreshCandidates, refreshStages } from './store.js';
import { toast, toastError, openDialog, confirmDialog } from './dialogs.js';
import { initPanels } from './panels.js';
import { initCanvas, canvasActions } from './canvas.js';
import { initLibrary, libraryActions } from './library.js';
import { initStage, stageActions } from './stage.js';
import { loadCatalog, wardrobeActions } from './wardrobe.js';
import { initViewport, viewportActions, captureReference } from './viewport.js';
import { initFilm, filmActions } from './film.js';
import { prefs, setPref } from './prefs.js';
import { play } from './sound.js';

const RAIL = [['library', 'library'], ['wear', 'shirt'], ['motion', 'pose'], ['face', 'face'], ['shape', 'components'], ['files', 'files'], ['validate', 'validate']];
const FIGURE_RAILS = ['wear', 'motion', 'face'];
const MAC = /Mac|iPhone|iPad/.test(navigator.platform || '');

/** Runs an action and reports any failure with its error code and correlation id. */
async function guarded(work) {
  try { return await work(); } catch (error) {
    play('error');
    if (error.code) toastError(error); else { console.error(error); toast(t('error.unexpected'), 'error'); }
    return undefined;
  }
}

/** The tabs that apply to the open asset: only a character has clothes, poses and a face. */
function rails() {
  const figure = !state.asset || state.asset.type === 'character';
  // A character is dressed and posed; anything else is shaped piece by piece.
  return RAIL.filter(([key]) => (figure ? key !== 'shape' : !FIGURE_RAILS.includes(key)));
}

function renderRail() {
  const rail = clear($('#rail'));
  const item = (key, iconName, current, onClick) => h('li', {}, h('button', { class: 'rail-item', type: 'button', 'aria-current': current ? 'page' : null, onClick }, icon(iconName, 24), h('span', { text: t(`rail.${key}`) })));
  add(rail,
    h('ul', {}, rails().map(([key, iconName]) => item(key, iconName, state.mode === 'assets' && state.rail === key, () => run('rail.set', key)))),
    h('ul', { class: 'rail-end' },
      item('stage', 'stage', state.mode === 'stage', () => run('mode.set', 'stage')),
      item('film', 'play_animation', state.mode === 'film', () => run('mode.set', 'film'))));
}

function renderHeader() {
  const stage = state.mode === 'stage';
  const title = clear($('#doc-title'));
  if (state.mode === 'film') {
    // A film has nothing to undo or save: it is written whole and played.
    const film = state.film.asset;
    add(title, film
      ? [h('h1', { text: film.name }), h('span', { class: 'muted', text: t(film.film.chapters?.length ? 'film.title_meta_long' : 'film.title_meta', { seconds: Math.round(film.film.shots.reduce((sum, shot) => sum + shot.seconds, 0)), minutes: Math.round(film.film.shots.reduce((sum, shot) => sum + shot.seconds, 0) / 60), chapters: film.film.chapters?.length || 0, shots: film.film.shots.length }) })]
      : h('h1', { class: 'muted', text: t('film.none_open') }));
    add(clear($('#header-actions')), h('button', { class: 'btn btn-light btn-icon', type: 'button', 'aria-pressed': String(prefs.sound), 'aria-label': t(prefs.sound ? 'header.sound_on' : 'header.sound_off'), title: t(prefs.sound ? 'header.sound_on' : 'header.sound_off'), onClick: () => run('sound.toggle') }, icon(prefs.sound ? 'sound' : 'mute', 20)));
    return;
  }
  const doc = stage ? state.stage : state.asset;
  // In the figure editor the name sits on the stage itself; the header names the document elsewhere.
  if (stage || state.shape === 'board') {
    add(title, doc
      ? [h('h1', { text: doc.name }), h('span', { class: 'muted', text: stage ? t('stage.title_meta', { version: doc.version, rate: doc.tick_rate }) : t('library.card_meta', { type: t(`type.${doc.type}`), version: doc.version }) })]
      : h('h1', { class: 'muted', text: t(stage ? 'stage.none_open' : 'header.no_asset') }));
  }

  const history = activeDoc();
  const round = (name, labelKey, action, { off = false, pressed } = {}) => h('button', { class: 'btn btn-light btn-icon', type: 'button', disabled: off, 'aria-pressed': pressed === undefined ? null : String(pressed), 'aria-label': t(labelKey), title: t(labelKey), onClick: () => run(action) }, icon(name, 20));
  const labelled = (name, labelKey, action, kind = 'light', off = false) => h('button', { class: `btn btn-${kind}`, type: 'button', disabled: off, onClick: () => run(action) }, icon(name, 18), h('span', { text: t(labelKey) }));
  add(clear($('#header-actions')),
    round('undo', 'header.undo', 'undo', { off: !doc || !history.undoStack.length }),
    round('redo', 'header.redo', 'redo', { off: !doc || !history.redoStack.length }),
    round(prefs.sound ? 'sound' : 'mute', prefs.sound ? 'header.sound_on' : 'header.sound_off', 'sound.toggle', { pressed: prefs.sound }),
    stage
      ? [labelled('validate', 'header.validate', 'validate', 'light', !doc), labelled('export', 'header.export', 'export', 'light', !doc)]
      : labelled('dice', 'header.randomize', 'look.random', 'light', !!state.asset && state.asset.type !== 'character'),
    labelled('save', 'header.save', 'save', 'primary', !doc));
}

function renderHints() {
  const bar = clear($('#hints'));
  const key = (...caps) => caps.map((cap) => h('kbd', { text: cap }));
  const hint = (caps, labelKey) => h('li', {}, key(...caps), h('span', { text: t(labelKey) }));
  const mod = MAC ? '⌘' : 'Ctrl';
  if (state.mode === 'stage') { add(bar, h('p', { text: t('statusbar.keys_stage') })); return; }
  if (state.mode === 'film') {
    add(bar, h('ul', { 'aria-label': t('hints.label') }, hint([t('hints.space')], 'hints.play'), hint(['←', '→'], 'hints.shot'), hint(['0'], 'hints.start')));
    return;
  }
  add(bar, h('ul', { 'aria-label': t('hints.label') },
    hint([t('hints.arrows')], 'hints.move'),
    hint(['Enter'], 'hints.pick'),
    hint(['Q', 'E'], 'hints.tabs'),
    hint(['R'], 'hints.random'),
    hint(['/'], 'hints.search'),
    hint([mod, 'S'], 'hints.save'),
    hint([mod, 'Z'], 'hints.undo')));
}

async function showExport(exported) {
  await openDialog({
    title: t('export.done'),
    content: [
      h('p', { text: t('export.body') }),
      h('dl', { class: 'facts' },
        h('dt', { text: t('export.path') }), h('dd', {}, h('code', { text: exported.path })),
        h('dt', { text: t('export.files') }), h('dd', { text: String(exported.files) }),
        h('dt', { text: t('export.checksum') }), h('dd', {}, h('code', { text: exported.checksum }))),
      h('p', { text: t('export.verify') }),
      h('pre', { class: 'mono', text: `cd "${exported.path}"\ncargo check && cargo test` }),
      exported.warnings.length ? h('details', {}, h('summary', { text: t('export.warnings', { count: exported.warnings.length }) }),
        h('ul', { class: 'issues' }, exported.warnings.map((issue) => h('li', { class: 'issue is-warning' }, icon('warn', 18), h('span', { text: `${t(`issue.${issue.code}`, { detail: issue.detail })} (${issue.field})` }))))) : null,
    ],
    actions: [{ label: t('common.close'), kind: 'primary', value: true }],
    wide: true,
  });
}

/** A failed quality gate is not a crash: show what blocks, and where to fix it. */
function reportBlocked(error) {
  if (error.code !== 'validation_failed') return false;
  state.issues = error.issues;
  play('error');
  toast(t('validate.blocked_toast', { count: error.issues.filter((issue) => issue.severity === 'error').length }), 'error');
  if (state.mode === 'assets') { state.rail = 'validate'; emit('rail'); }
  else openDialog({ title: t('validate.blocked'), content: h('ul', { class: 'issues' }, error.issues.map((issue) => h('li', { class: 'issue is-error' }, icon('error', 18), h('span', { text: `${t(`issue.${issue.code}`, { detail: issue.detail })} (${issue.field})` })))), actions: [{ label: t('common.close'), kind: 'primary', value: true }] });
  return true;
}

function registerActions() {
  const opened = () => {
    setPref('lastAsset', state.asset?.id || '');
    if (!rails().some(([key]) => key === state.rail)) state.rail = state.asset?.type === 'character' ? 'wear' : 'shape';
    emit('rail');
    emit('assets');
  };
  const actions = {
    'mode.set': async (mode) => {
      await activeDoc().flush();
      state.mode = mode;
      $('#shell').dataset.mode = mode;
      if (mode === 'stage' && !state.stage && state.stages.length) await run('stage.open', state.stages[0].id);
      emit('mode');
    },
    'rail.set': async (rail) => {
      state.rail = rail;
      play('tab');
      if (state.mode !== 'assets') return run('mode.set', 'assets');
      if (rail === 'library') state.packages = (await api.get('/packages')).packages;
      emit('rail');
      return undefined;
    },
    'rail.step': (direction) => {
      const keys = rails().map(([key]) => key);
      const at = Math.max(0, keys.indexOf(state.rail));
      return run('rail.set', keys[(at + direction + keys.length) % keys.length]);
    },
    'asset.open': (id) => guarded(async () => { await openAsset(id); opened(); }),
    // A template is a starting point, never edited in place: picking one makes a copy.
    'library.pick': (asset) => (asset.film ? run('film.open', asset.id) : asset.template ? run('asset.create', { type: asset.type, name: asset.name, template_id: asset.id }) : run('asset.open', asset.id)),
    'character.new': () => run('asset.create', { type: 'character', name: t('library.new_character_name'), template_id: null }),
    'variant.open': ({ assetId, variantId }) => guarded(async () => {
      await openAsset(assetId);
      state.compare = { a: 'base', b: variantId };
      state.canvasMode = 'compare';
      setPref('shape', 'board');
      emit('prefs');
      opened();
      emit('view');
    }),
    'asset.create': async (payload) => {
      const saved = await guarded(async () => { await assetDoc.flush(); return api.post('/assets', payload); });
      if (saved) await run('asset.adopt', saved);
    },
    // Opens an asset the server just created (from a template, a blank or a recipe).
    'asset.adopt': (saved) => guarded(async () => {
      await assetDoc.flush();
      await refreshLibrary();
      await openAsset(saved.asset.id);
      opened();
      play('pick');
      toast(t('toast.created', { name: saved.asset.name }), 'success');
      // A new figure gets its reference views at once, so the board and the Stage can show it.
      await captureReference();
    }),
    'asset.delete': () => guarded(async () => {
      const asset = state.asset;
      if (!asset || !(await confirmDialog({ title: t('delete.title', { name: asset.name }), body: t('delete.body'), confirmLabel: t('delete.confirm'), danger: true }))) return;
      await assetDoc.flush();
      await api.delete(`/assets/${asset.id}`);
      assetDoc.load(null);
      Object.assign(state, { issues: [], history: [], candidates: [], rail: 'library' });
      setPref('lastAsset', '');
      await refreshLibrary();
      emit('asset', { source: 'load' });
      emit('rail');
      toast(t('toast.deleted', { name: asset.name }), 'success');
    }),
    'asset.restore': (id) => guarded(async () => { const saved = await api.post(`/assets/${id}/restore`); await refreshLibrary(); toast(t('toast.restored', { name: saved.asset.name }), 'success'); }),
    'asset.import': (name) => guarded(async () => {
      const saved = await api.post('/import', { name });
      await refreshLibrary();
      await run('asset.open', saved.asset.id);
      toast(t('toast.imported', { name: saved.asset.name, version: saved.asset.version }), 'success');
    }),
    'asset.publish': () => guarded(async () => {
      await assetDoc.flush();
      try { applySaved(await api.post(`/assets/${state.asset.id}/publish`), { versioned: true }); } catch (error) { if (!reportBlocked(error)) throw error; return; }
      await Promise.all([refreshHistory(), refreshLibrary()]);
      toast(t('toast.published', { version: state.asset.version }), 'success');
    }),
    'asset.toggleLock': (key) => edit((asset) => { asset.locks = asset.locks.includes(key) ? asset.locks.filter((lock) => lock !== key) : [...asset.locks, key]; }, { source: 'structure' }),
    undo: () => { activeDoc().undo(); play('tab'); },
    redo: () => { activeDoc().redo(); play('tab'); },
    'sound.toggle': () => { setPref('sound', !prefs.sound); play('pick'); renderHeader(); },
    save: () => guarded(async () => {
      if (state.mode === 'stage') return run('stage.save');
      if (!state.asset) return undefined;
      await assetDoc.flush();
      // The figure is the source of the reference views: render them before the version is cut.
      await captureReference();
      applySaved(await api.post(`/assets/${state.asset.id}/save`), { versioned: true });
      await Promise.all([refreshHistory(), refreshLibrary()]);
      play('save');
      return toast(t('toast.saved', { version: state.asset.version }), 'success');
    }),
    validate: () => guarded(async () => {
      if (state.mode === 'stage') return run('stage.validate');
      if (!state.asset) return undefined;
      await assetDoc.flush();
      state.issues = (await api.get(`/assets/${state.asset.id}/validate`)).issues;
      state.rail = 'validate';
      emit('rail');
      return emit('issues');
    }),
    export: () => guarded(async () => {
      if (state.mode === 'stage') return run('stage.export');
      if (!state.asset) return undefined;
      await assetDoc.flush();
      try { await showExport(await api.post(`/assets/${state.asset.id}/export`)); } catch (error) { if (!reportBlocked(error)) throw error; }
      return undefined;
    }),
    compare: () => { setPref('shape', 'board'); emit('prefs'); return run('canvas.mode', 'compare'); },
    'generate.run': (request) => guarded(async () => {
      await assetDoc.flush();
      const { candidates } = await api.post('/generate', request);
      await refreshCandidates();
      if (!request.asset_id) { state.candidates = [...candidates, ...state.candidates.filter((known) => !candidates.some((fresh) => fresh.id === known.id))]; emit('candidates'); }
      toast(t('toast.generated', { count: candidates.length }), 'success');
    }),
    'candidate.review': ({ id, verdict }) => guarded(async () => {
      await assetDoc.flush();
      const result = await api.post(`/candidates/${id}/${verdict}`);
      if (verdict === 'approve' || verdict === 'promote') {
        await refreshLibrary();
        await openAsset(result.asset.id);
        state.unsaved = true;
        opened();
        toast(t(verdict === 'approve' ? 'toast.approved' : 'toast.promoted'), 'success');
      } else {
        await refreshCandidates();
        if (!state.asset) { state.candidates = state.candidates.filter((candidate) => candidate.id !== id); if (verdict === 'regenerate') state.candidates = [...result.candidates, ...state.candidates]; emit('candidates'); }
      }
    }),
    'relation.attach': (request) => guarded(async () => { await assetDoc.flush(); applySaved(await api.post(`/assets/${state.asset.id}/attachments`, request)); state.unsaved = true; emit('status'); toast(t('toast.attached'), 'success'); }),
    'relation.detach': (attachmentId) => guarded(async () => { await assetDoc.flush(); applySaved(await api.delete(`/assets/${state.asset.id}/attachments/${attachmentId}`)); state.unsaved = true; emit('status'); }),
    'history.diff': (snapshot) => guarded(async () => {
      await assetDoc.flush();
      const { changes } = await api.get(`/assets/${state.asset.id}/diff`, { from: snapshot.id });
      const show = (value) => (typeof value === 'string' ? value : JSON.stringify(value));
      await openDialog({
        title: t('diff.title', { version: snapshot.version }),
        content: changes.length
          ? h('table', { class: 'diff' }, h('thead', {}, h('tr', {}, h('th', { scope: 'col', text: t('diff.field') }), h('th', { scope: 'col', text: t('diff.before') }), h('th', { scope: 'col', text: t('diff.after') }))),
            h('tbody', {}, changes.map((change) => h('tr', {}, h('th', { scope: 'row' }, h('code', { text: change.path })), h('td', { class: 'mono', text: show(change.before) }), h('td', { class: 'mono', text: show(change.after) })))))
          : h('p', { text: t('diff.none') }),
        actions: [{ label: t('common.close'), kind: 'primary', value: true }],
        wide: true,
      });
    }),
    'history.restore': (snapshot) => guarded(async () => {
      if (!(await confirmDialog({ title: t('restore.title', { version: snapshot.version }), body: t('restore.body'), confirmLabel: t('common.restore') }))) return;
      await assetDoc.flush();
      applySaved(await api.post(`/assets/${state.asset.id}/history/${snapshot.id}/restore`));
      state.unsaved = true;
      await refreshHistory();
    }),
    ...canvasActions,
    ...libraryActions,
    ...viewportActions,
    ...wardrobeActions({ guarded }),
    ...filmActions({ guarded }),
    ...stageActions({ guarded, showExport, reportBlocked }),
  };
  for (const [name, action] of Object.entries(actions)) register(name, action);
}

const typing = (event) => /^(INPUT|TEXTAREA|SELECT)$/.test(event.target.tagName) || event.target.isContentEditable;

/** Arrow keys walk the tile grid of the open panel, row by row. */
function moveTile(dx, dy) {
  const all = [...document.querySelectorAll('#panel .tile')];
  if (!all.length) return false;
  const current = all.indexOf(document.activeElement);
  if (current < 0) { (all.find((tile) => tile.classList.contains('is-picked')) || all[0]).focus(); return true; }
  const own = all.filter((tile) => tile.closest('.tiles') === all[current].closest('.tiles'));
  const columns = own.filter((tile) => tile.offsetTop === own[0].offsetTop).length || 1;
  const at = own.indexOf(all[current]) + dx + dy * columns;
  if (at >= 0 && at < own.length) own[at].focus();
  else {
    // Past the edge of one grid: continue into the next or previous grid of the panel.
    const next = all[current + (dx + dy > 0 ? own.length - own.indexOf(all[current]) : -own.indexOf(all[current]) - 1)];
    next?.focus();
  }
  return true;
}

function bindKeyboard() {
  const arrows = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
  window.addEventListener('keydown', (event) => {
    if (document.querySelector('dialog[open]')) return;
    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    if (mod && key === 's') { event.preventDefault(); run('save'); return; }
    if (event.key === 'Escape' && run('display.close')) return;
    if (typing(event)) { if (event.key === 'Escape') event.target.blur(); return; } // inside a field the browser's own undo and arrows apply
    if (mod && key === 'z') { event.preventDefault(); run(event.shiftKey ? 'redo' : 'undo'); return; }
    if (mod && key === 'y') { event.preventDefault(); run('redo'); return; }
    if (state.mode === 'stage') { run('stage.key', event); return; }
    if (mod || event.altKey) return;
    if (state.mode === 'film') {
      if (event.key === ' ' && event.target.tagName !== 'BUTTON') { event.preventDefault(); run('film.toggle'); }
      else if (event.key === 'ArrowRight') run('film.step', 1);
      else if (event.key === 'ArrowLeft') run('film.step', -1);
      else if (event.key === '0' || event.key === 'Home') run('film.seek', 0);
      return;
    }
    const figure = state.shape !== 'board';
    if (arrows[event.key] && !event.target.closest('.board, .seg, .slots, .swatch-grid')) { if (moveTile(...arrows[event.key])) event.preventDefault(); return; }
    if (key === 'q') run('rail.step', -1);
    else if (key === 'e') run('rail.step', 1);
    else if (key === 'r') run('look.random');
    else if (event.key === '/') { event.preventDefault(); const box = document.querySelector('#panel [data-search]'); if (box) box.focus(); else run('rail.set', 'library').then(() => document.querySelector('#panel [data-search]')?.focus()); }
    else if (/^[1-6]$/.test(event.key)) { if (figure) run('angle.set', ['front', 'three_quarter', 'side', 'back', 'top', 'face'][Number(event.key) - 1]); else run('view.set', state.meta.views[Number(event.key) - 1]); }
    else if (event.key === '+' || event.key === '=') { if (figure) run('stage.zoom', 0.88); else run('zoom.in'); }
    else if (event.key === '-') { if (figure) run('stage.zoom', 1.14); else run('zoom.out'); }
    else if (event.key === '0') { if (figure) run('angle.set', 'front'); else run('zoom.fit'); }
  });
}

async function boot() {
  await setLanguage(preferredLanguage());
  [state.meta] = await Promise.all([api.get('/meta'), loadCatalog()]);
  registerActions();
  await run('llm.load');
  initPanels();
  initCanvas();
  initLibrary();
  initStage();
  initViewport();
  initFilm();
  on(['rail', 'mode', 'lang', 'asset'], renderRail);
  on(['asset', 'stage', 'mode', 'lang', 'status', 'view', 'shape', 'film'], renderHeader);
  on(['mode', 'lang'], renderHints);
  on('lang', () => apply(document));
  on('error', ({ error }) => (error.code ? toastError(error) : toast(t('error.unexpected'), 'error')));
  bindKeyboard();
  window.addEventListener('beforeunload', () => { activeDoc().flush(); });
  await Promise.all([refreshLibrary(), refreshStages()]);
  state.packages = (await api.get('/packages')).packages;
  // Pick up where the last visit stopped, when that asset still exists.
  if (prefs.lastAsset && state.catalog.some((view) => view.asset.id === prefs.lastAsset)) await openAsset(prefs.lastAsset).catch(() => setPref('lastAsset', ''));
  emit('mode');
  emit('rail');
}

boot().catch((error) => {
  console.error(error);
  document.getElementById('studio').append(h('div', { class: 'empty', role: 'alert' }, h('h2', { text: has('error.boot') ? t('error.boot') : 'Asset Studio could not start' }), h('p', { text: String(error.message || error) })));
});
