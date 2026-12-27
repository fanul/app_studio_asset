// Composition root of the UI: boots the modules, renders the header, rail and status
// bar, and registers the commands of the action layer.

import { h, clear, $, add } from './dom.js';
import { icon } from './icons.js';
import { t, has, setLanguage, preferredLanguage, language, LANGUAGES, apply } from './i18n.js';
import { api, lastRequest } from './api.js';
import { state, on, emit, run, register, assetDoc, activeDoc, edit, openAsset, applySaved, refreshLibrary, refreshHistory, refreshCandidates, refreshStages } from './store.js';
import { toast, toastError, openDialog, confirmDialog } from './dialogs.js';
import { initPanels } from './panels.js';
import { initCanvas, canvasActions } from './canvas.js';
import { initLibrary, libraryActions } from './library.js';
import { initStage, stageActions } from './stage.js';

const RAIL = ['library', 'generate', 'components', 'appearance', 'pose', 'relations', 'files', 'metadata', 'validate'];
let randomScope = 'unlocked';

/** Runs an action and reports any failure with its error code and correlation id. */
async function guarded(work) {
  try { return await work(); } catch (error) {
    if (error.code) toastError(error); else { console.error(error); toast(t('error.unexpected'), 'error'); }
    return undefined;
  }
}

function renderRail() {
  const rail = clear($('#rail'));
  const item = (key, iconName, current, onClick) => h('li', {}, h('button', { class: 'rail-item', type: 'button', 'aria-current': current ? 'page' : null, onClick }, icon(iconName, 22), h('span', { text: t(`rail.${key}`) })));
  add(rail, 
    h('ul', {}, RAIL.map((key) => item(key, key, state.mode === 'assets' && state.rail === key, () => run('rail.set', key)))),
    h('ul', { class: 'rail-end' }, item('stage', 'stage', state.mode === 'stage', () => run('mode.set', 'stage'))));
}

function saveStateLabel() {
  return { idle: 'status.idle', pending: 'status.pending', saving: 'status.saving', saved: 'status.saved', error: 'status.error' }[state.saveState];
}

function renderHeader() {
  const stage = state.mode === 'stage';
  const doc = stage ? state.stage : state.asset;
  const title = clear($('#doc-title'));
  if (doc) {
    add(title, 
      h('h1', { text: doc.name }),
      h('span', { class: 'muted', text: stage ? t('stage.title_meta', { version: doc.version, rate: doc.tick_rate }) : t('library.card_meta', { type: t(`type.${doc.type}`), version: doc.version }) }));
  } else {
    add(title, h('h1', { class: 'muted', text: t(stage ? 'stage.none_open' : 'header.no_asset') }));
  }

  const history = activeDoc();
  const disabled = !doc;
  const iconButton = (name, labelKey, action, { off = disabled, pressed } = {}) => h('button', { class: `btn btn-icon ${pressed ? 'is-on' : 'btn-ghost'}`, type: 'button', disabled: off, 'aria-pressed': pressed === undefined ? null : String(pressed), 'aria-label': t(labelKey), title: t(labelKey), onClick: () => run(action) }, icon(name, 20));
  const labelled = (name, labelKey, action, kind = 'ghost', off = disabled) => h('button', { class: `btn btn-${kind}`, type: 'button', disabled: off, onClick: () => run(action) }, icon(name, 18), h('span', { text: t(labelKey) }));
  const scope = h('select', { 'aria-label': t('header.randomize_scope'), disabled: disabled || stage, onChange: () => { randomScope = scope.value; } },
    ['entire', 'component', 'unlocked'].map((value) => h('option', { value, text: t(`scope.${value}`), selected: randomScope === value })));
  const languageSelect = h('select', { 'aria-label': t('header.language'), onChange: async () => { await setLanguage(languageSelect.value); emit('lang'); } },
    LANGUAGES.map((entry) => h('option', { value: entry.code, text: entry.name, selected: entry.code === language() })));

  add(clear($('#header-actions')), 
    iconButton('undo', 'header.undo', 'undo', { off: disabled || !history.undoStack.length }),
    iconButton('redo', 'header.redo', 'redo', { off: disabled || !history.redoStack.length }),
    h('span', { class: `save-state is-${state.saveState}`, id: 'save-state' }, icon(state.saveState === 'error' ? 'error' : state.saveState === 'saved' ? 'check' : 'info', 16), h('span', { text: t(saveStateLabel()) })),
    h('span', { class: 'toolbar-gap' }),
    h('div', { class: 'joined' }, labelled('dice', 'header.randomize', 'randomize', 'ghost', disabled || stage), scope),
    iconButton('compare', 'header.compare', 'compare', { off: disabled || stage, pressed: !stage && state.canvasMode === 'compare' }),
    labelled('validate', 'header.validate', 'validate'),
    labelled('save', 'header.save', 'save', 'primary'),
    labelled('export', 'header.export', 'export'),
    h('span', { class: 'language' }, icon('globe', 18), languageSelect));
}

function renderStatus() {
  const bar = clear($('#statusbar'));
  const meta = state.meta;
  add(bar, 
    h('span', { text: t('statusbar.counts', { assets: state.catalog.length, stages: state.stages.length }) }),
    h('span', { text: t('statusbar.schema', { schema: meta.schema_version, api: meta.api_version, template: meta.export_template_version }) }),
    lastRequest.correlationId ? h('span', { class: 'mono', title: t('statusbar.request_title'), text: t('statusbar.request', { id: lastRequest.correlationId.slice(0, 8) }) }) : null,
    h('span', { class: 'statusbar-end', text: t(state.mode === 'stage' ? 'statusbar.keys_stage' : 'statusbar.keys_assets') }));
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
  toast(t('validate.blocked_toast', { count: error.issues.filter((issue) => issue.severity === 'error').length }), 'error');
  if (state.mode === 'assets') { state.rail = 'validate'; emit('rail'); }
  else openDialog({ title: t('validate.blocked'), content: h('ul', { class: 'issues' }, error.issues.map((issue) => h('li', { class: 'issue is-error' }, icon('error', 18), h('span', { text: `${t(`issue.${issue.code}`, { detail: issue.detail })} (${issue.field})` })))), actions: [{ label: t('common.close'), kind: 'primary', value: true }] });
  return true;
}

function registerActions() {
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
      if (state.mode !== 'assets') return run('mode.set', 'assets');
      if (rail === 'library') state.packages = (await api.get('/packages')).packages;
      emit('rail');
    },
    'asset.open': (id) => guarded(async () => {
      await openAsset(id);
      if (state.rail === 'library') state.rail = 'components';
      emit('rail');
      emit('assets');
    }),
    'variant.open': ({ assetId, variantId }) => guarded(async () => {
      await openAsset(assetId);
      state.compare = { a: 'base', b: variantId };
      state.canvasMode = 'compare';
      state.rail = 'components';
      emit('rail');
      emit('view');
      emit('assets');
    }),
    'asset.create': (payload) => guarded(async () => {
      const saved = await api.post('/assets', payload);
      await refreshLibrary();
      await run('asset.open', saved.asset.id);
      toast(t('toast.created', { name: saved.asset.name }), 'success');
    }),
    'asset.delete': () => guarded(async () => {
      const asset = state.asset;
      if (!asset || !(await confirmDialog({ title: t('delete.title', { name: asset.name }), body: t('delete.body'), confirmLabel: t('delete.confirm'), danger: true }))) return;
      await assetDoc.flush();
      await api.delete(`/assets/${asset.id}`);
      assetDoc.load(null);
      Object.assign(state, { issues: [], history: [], candidates: [], rail: 'library' });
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
    undo: () => activeDoc().undo(),
    redo: () => activeDoc().redo(),
    save: () => guarded(async () => {
      if (state.mode === 'stage') return run('stage.save');
      if (!state.asset) return undefined;
      await assetDoc.flush();
      applySaved(await api.post(`/assets/${state.asset.id}/save`), { versioned: true });
      await Promise.all([refreshHistory(), refreshLibrary()]);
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
    randomize: () => guarded(async () => {
      if (!state.asset || state.mode !== 'assets') return;
      if (randomScope === 'component' && !state.component) { toast(t('toast.pick_component'), 'error'); state.rail = 'components'; emit('rail'); return; }
      await assetDoc.flush();
      const before = structuredClone(state.asset);
      const saved = await api.post(`/assets/${state.asset.id}/randomize`, { scope: randomScope, component: randomScope === 'component' ? state.component : null });
      applySaved(saved);
      assetDoc.undoStack.push(before); // one undo step back to the state before randomizing
      state.unsaved = true;
      await Promise.all([refreshHistory(), refreshLibrary()]);
      toast(t('toast.randomized'), 'success');
    }),
    compare: () => run('canvas.mode', state.canvasMode === 'compare' ? 'board' : 'compare'),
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
        if (state.rail === 'library') state.rail = 'components';
        emit('rail');
        emit('assets');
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
    ...stageActions({ guarded, showExport, reportBlocked }),
  };
  for (const [name, action] of Object.entries(actions)) register(name, action);
}

const typing = (event) => /^(INPUT|TEXTAREA|SELECT)$/.test(event.target.tagName) || event.target.isContentEditable;

function bindKeyboard() {
  window.addEventListener('keydown', (event) => {
    if (document.querySelector('dialog[open]')) return;
    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    if (mod && key === 's') { event.preventDefault(); run('save'); return; }
    if (typing(event)) return; // inside a field the browser's own undo and arrows apply
    if (mod && key === 'z') { event.preventDefault(); run(event.shiftKey ? 'redo' : 'undo'); return; }
    if (mod && key === 'y') { event.preventDefault(); run('redo'); return; }
    if (state.mode === 'stage') { run('stage.key', event); return; }
    if (mod || event.altKey) return;
    const view = state.meta.views[Number(event.key) - 1];
    if (view) run('view.set', view);
    else if (event.key === '+' || event.key === '=') run('zoom.in');
    else if (event.key === '-') run('zoom.out');
    else if (event.key === '0') run('zoom.fit');
  });
}

async function boot() {
  await setLanguage(preferredLanguage());
  state.meta = await api.get('/meta');
  registerActions();
  initPanels();
  initCanvas();
  initLibrary();
  initStage();
  on(['rail', 'mode', 'lang'], renderRail);
  on(['asset', 'stage', 'mode', 'lang', 'status', 'view'], renderHeader);
  on(['assets', 'stages', 'status', 'mode', 'lang'], renderStatus);
  on('lang', () => apply(document));
  on('error', ({ error }) => (error.code ? toastError(error) : toast(t('error.unexpected'), 'error')));
  bindKeyboard();
  window.addEventListener('beforeunload', () => { activeDoc().flush(); });
  await Promise.all([refreshLibrary(), refreshStages()]);
  state.packages = (await api.get('/packages')).packages;
  emit('mode');
  emit('rail');
}

boot().catch((error) => {
  console.error(error);
  document.getElementById('canvas').append(h('div', { class: 'empty', role: 'alert' }, h('h2', { text: has('error.boot') ? t('error.boot') : 'Asset Studio could not start' }), h('p', { text: String(error.message || error) })));
});
