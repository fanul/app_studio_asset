// Client state, the action layer and the two editable documents (asset, stage).
//
// Action layer: every command has one named entry point (`run('save')`). Buttons,
// keyboard shortcuts and pointer gestures all go through it, so mouse, keyboard and
// touch can never drift apart.

import { api } from './api.js';

const clone = (value) => (value === null || value === undefined ? value : structuredClone(value));

export const state = {
  meta: null,
  mode: 'assets', // 'assets' | 'stage' | 'film'
  rail: 'library', // 'library' | 'wear' | 'motion' | 'face' | 'files' | 'validate'
  // figure editor
  shape: '3d', // what the stage shows: '3d' | 'paper' | 'both' | 'board'
  angle: 'front', // camera preset, or null after a free orbit
  slot: 'top',
  colorIndex: 0,
  partQuery: '',
  poseQuery: '',
  motionTab: 'pose', // 'pose' | 'motion'
  motionPlaying: !window.matchMedia('(prefers-reduced-motion: reduce)').matches,
  compose: { text: '', result: '', missed: false },
  recipe: { brief: '', type: 'character', prompt: '', answer: '', issues: [], error: '' },
  folds: new Set(), // ids of the open collapsible sections
  // the film page: the open film asset and the idea being written
  film: { asset: null, idea: '', seconds: 30, busy: false, note: '', issues: [], prompt: '', answer: '', telemetry: null, played: null, measuring: false, measureNote: '', minutes: 20, notes: '', longBusy: false, longNote: '', review: null, reviewBusy: false, reviewNote: '' },
  // the connected language model: status never holds the key
  llm: { status: null, models: [], modelsState: 'idle', modelsError: '', busy: false, done: false, note: '' },
  // library
  assets: [],
  catalog: [], // every live asset, unfiltered: pickers, relations and the stage read this
  deleted: [],
  packages: [],
  filter: { q: '', type: '', status: '', style: '', license: '', rig: '', tab: 'all' },
  libraryState: 'loading', // 'loading' | 'ready' | 'error'
  // active asset
  issues: [],
  history: [],
  unsaved: false,
  component: null,
  candidates: [],
  selection: null, // { kind: 'pivot' | 'anchor' | 'slot', id }
  // canvas
  view: 'front',
  background: 'checkerboard',
  overlays: { grid: true, scale: true, bounds: false, pivot: true, anchors: true, skeleton: false, collision: false, fit: true },
  canvasMode: 'board', // 'board' | 'before_after' | 'compare'
  compare: { a: 'base', b: 'base' },
  // stage
  stages: [],
  simulation: null,
  stageSelection: [], // actor/obstacle ids
  actionSelection: null, // { actorId, actionId }
  tick: 0,
  playing: false,
  loop: false,
  speed: 1,
  dropAs: 'actor', // how an item lands on the stage: 'actor' | 'obstacle'
  stageView: { grid: true, snap: true, rulers: true, guides: true, safe: false },
  guides: [], // { axis: 'x' | 'y', at }
  saveState: 'idle', // 'idle' | 'pending' | 'saving' | 'saved' | 'error'
  get asset() { return assetDoc.value; },
  get stage() { return stageDoc.value; },
};

const listeners = {};
/** Subscribe to one or more topics. */
export function on(topics, fn) {
  for (const topic of [].concat(topics)) (listeners[topic] ||= []).push(fn);
}
export function emit(topic, detail = {}) {
  for (const fn of listeners[topic] || []) fn(detail);
}

const actions = {};
export function register(name, fn) {
  actions[name] = fn;
}
export function run(name, payload) {
  const action = actions[name];
  if (!action) { console.warn(`unknown action ${name}`); return undefined; }
  return action(payload);
}

function setSaveState(value) {
  state.saveState = value;
  emit('status');
}

/** An editable document with undo/redo and debounced, serialized autosave. */
class Doc {
  constructor({ topic, persist, onSaved }) {
    Object.assign(this, { topic, persist, onSaved, value: null, undoStack: [], redoStack: [], revision: 0, savedRevision: 0, timer: null, inflight: null, lastKey: null, lastAt: 0 });
  }

  load(value) {
    clearTimeout(this.timer);
    Object.assign(this, { value, undoStack: [], redoStack: [], revision: 0, savedRevision: 0, lastKey: null });
  }

  /**
   * Apply an edit. `coalesce` groups rapid edits of the same field into one undo step.
   * `source` tells renderers how much to redraw ('edit' keeps focused forms as they are).
   */
  edit(mutator, { coalesce = null, source = 'edit', delay = 500 } = {}) {
    if (!this.value) return;
    const now = performance.now();
    if (!(coalesce && coalesce === this.lastKey && now - this.lastAt < 1500)) {
      this.undoStack.push(clone(this.value));
      if (this.undoStack.length > 100) this.undoStack.shift();
      this.redoStack = [];
    }
    this.lastKey = coalesce;
    this.lastAt = now;
    mutator(this.value);
    this.touch(source, delay);
  }

  /** Records a gesture that already changed the value in place: `before` becomes one undo step. */
  commit(before, source = 'structure') {
    this.undoStack.push(before);
    if (this.undoStack.length > 100) this.undoStack.shift();
    this.redoStack = [];
    this.lastKey = null;
    this.touch(source, 300);
  }

  /** Changes derived data (such as rendered reference views) without adding an undo step. */
  amend(mutator) {
    if (!this.value) return;
    mutator(this.value);
    this.touch('server', 0);
  }

  touch(source, delay) {
    this.revision += 1;
    state.unsaved = true;
    emit(this.topic, { source });
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.flush(), delay);
    setSaveState('pending');
  }

  step(from, to) {
    if (!from.length) return;
    to.push(clone(this.value));
    this.value = from.pop();
    this.lastKey = null;
    this.touch('history', 0);
  }
  undo() { this.step(this.undoStack, this.redoStack); }
  redo() { this.step(this.redoStack, this.undoStack); }

  /** Writes pending changes now. Saves never overlap; a newer edit wins over an older response. */
  async flush() {
    clearTimeout(this.timer);
    this.timer = null;
    if (!this.value || this.revision === this.savedRevision) return;
    if (this.inflight) { await this.inflight.catch(() => {}); return this.flush(); }
    const revision = this.revision;
    setSaveState('saving');
    this.inflight = this.persist(clone(this.value))
      .then((result) => {
        this.savedRevision = revision;
        this.onSaved(result, revision === this.revision);
        setSaveState(revision === this.revision ? 'saved' : 'pending');
      })
      .catch((error) => { setSaveState('error'); emit('error', { error }); })
      .finally(() => { this.inflight = null; });
    return this.inflight;
  }
}

export const assetDoc = new Doc({
  topic: 'asset',
  persist: (asset) => api.put(`/assets/${asset.id}`, asset),
  onSaved: (result, current) => {
    state.issues = result.issues;
    // The server returns the canonical manifest (normalized tags, pruned variants, relations).
    if (current) assetDoc.value = result.asset;
    const listed = state.assets.find((view) => view.asset.id === result.asset.id);
    if (listed) listed.asset = result.asset;
    emit('asset', { source: 'server' });
    emit('assets');
  },
});

export const stageDoc = new Doc({
  topic: 'stage',
  persist: (stage) => api.put(`/stages/${stage.id}`, stage),
  onSaved: (result, current) => {
    if (current) {
      // Keep the local document (the user may be mid-drag); adopt server-derived fields.
      stageDoc.value.final_state = result.stage.final_state;
      stageDoc.value.updated_at = result.stage.updated_at;
      for (const actor of stageDoc.value.actors) actor.asset_version = result.stage.actors.find((a) => a.id === actor.id)?.asset_version ?? actor.asset_version;
      state.simulation = result.simulation;
      emit('sim');
    }
  },
});

export const activeDoc = () => (state.mode === 'stage' ? stageDoc : assetDoc);
export const edit = (mutator, options) => assetDoc.edit(mutator, options);
export const editStage = (mutator, options) => stageDoc.edit(mutator, options);

export async function refreshLibrary() {
  try {
    const query = { ...state.filter, tab: state.filter.tab };
    const [live, deleted, catalog] = await Promise.all([api.get('/assets', query), api.get('/assets', { include_deleted: true }), api.get('/assets')]);
    state.assets = live.assets;
    state.catalog = catalog.assets;
    state.deleted = deleted.assets;
    state.libraryState = 'ready';
  } catch (error) {
    state.libraryState = 'error';
    emit('error', { error });
  }
  emit('assets');
}

function adopt(saved) {
  assetDoc.load(saved.asset);
  state.issues = saved.issues;
  state.selection = null;
}

export async function refreshHistory() {
  const asset = state.asset;
  if (!asset) return;
  state.history = (await api.get(`/assets/${asset.id}/history`)).snapshots;
  const lastSave = state.history.find((snapshot) => snapshot.reason === 'save');
  if (!lastSave) state.unsaved = true;
  else {
    const { changes } = await api.get(`/assets/${asset.id}/diff`, { from: lastSave.id });
    state.unsaved = changes.some((change) => change.path !== '/updated_at');
  }
  emit('history');
  emit('status');
}

export async function openAsset(id) {
  await assetDoc.flush();
  const saved = await api.get(`/assets/${id}`);
  adopt(saved);
  state.candidates = [];
  state.component = null;
  state.canvasMode = 'board';
  state.compare = { a: 'base', b: saved.asset.variants[0]?.id || 'base' };
  setSaveState('idle');
  emit('asset', { source: 'load' });
  await Promise.all([refreshHistory(), refreshCandidates()]);
}

export async function refreshCandidates() {
  const asset = state.asset;
  const query = asset ? { asset_id: asset.id } : {};
  const all = (await api.get('/candidates', query)).candidates;
  state.candidates = all.filter((candidate) => candidate.status === 'pending' && (asset ? true : !candidate.asset_id));
  emit('candidates');
}

/** Replace the active asset with a server result (after save, publish, approve...). */
export function applySaved(saved, { versioned = false } = {}) {
  const keepUndo = assetDoc.undoStack;
  assetDoc.load(saved.asset);
  assetDoc.undoStack = keepUndo;
  state.issues = saved.issues;
  if (versioned) state.unsaved = false;
  setSaveState('saved');
  emit('asset', { source: 'load' });
}

export async function openStage(id) {
  await stageDoc.flush();
  const result = await api.get(`/stages/${id}`);
  stageDoc.load(result.stage);
  Object.assign(state, { simulation: result.simulation, stageSelection: [], actionSelection: null, tick: 0, playing: false, guides: [] });
  setSaveState('idle');
  emit('stage', { source: 'load' });
  emit('sim');
}

export async function refreshStages() {
  state.stages = (await api.get('/stages')).stages;
  emit('stages');
}
