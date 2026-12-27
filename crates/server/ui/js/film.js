// Films: the page where an idea becomes a script and the script plays as a silent
// film, performed by the library's own figures and objects. Two parts live here: the
// player, which only knows a film and the subjects that act in it, and the page around
// it (idea form, script, cast, saved films).

import * as THREE from '../vendor/three/three.module.js';
import { h, add, clear, $, uid } from './dom.js';
import { icon } from './icons.js';
import { t } from './i18n.js';
import { api } from './api.js';
import { state, on, emit, run, refreshLibrary } from './store.js';
import { toast, toastError, confirmDialog } from './dialogs.js';
import { buildFigure, buildModel, poseOf, movePose } from './figure.js';
import { addLights, place } from './studio.js';
import { wardrobe, subjectOf, assetArt } from './wardrobe.js';
import { play as sound } from './sound.js';

const DEG = Math.PI / 180;
const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

// What each backdrop looks like: the sky behind everything and the ground underfoot.
const BACKDROPS = {
  day: { sky: '#BFE3F5', ground: '#9CCB86' },
  field: { sky: '#CDE9F7', ground: '#8FC46B' },
  dusk: { sky: '#F6C9A0', ground: '#B58A5F' },
  night: { sky: '#232842', ground: '#2F3A4F' },
  sea: { sky: '#BFE3F5', ground: '#4B9CC4' },
  sky: { sky: '#8FCBEA', ground: null },
  indoor: { sky: '#F3ECD8', ground: '#D9C8A6' },
};
// How far back the camera stands for each framing.
const FRAMES = { wide: 15, medium: 9, close: 5 };
const EASES = {
  linear: (p) => p,
  in: (p) => p * p,
  out: (p) => 1 - (1 - p) ** 2,
  in_out: (p) => (p < 0.5 ? 2 * p * p : 1 - ((-2 * p + 2) ** 2) / 2),
};
const clamp01 = (value) => Math.max(0, Math.min(1, value));
const lerp = (a, b, p) => a + (b - a) * p;
/** A fixed pseudo-random number in 0..1 for a copy: the same film always looks the same. */
const scatter = (index, salt) => { const x = Math.sin(index * 127.1 + salt * 311.7) * 43758.5453; return x - Math.floor(x); };

/* ---------- player ---------- */

export class FilmPlayer {
  constructor(host, { onTime }) {
    this.host = host;
    this.onTime = onTime;
    this.renderer = new THREE.WebGLRenderer({ antialias: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.canvas = this.renderer.domElement;
    this.canvas.className = 'film-canvas';
    this.canvas.setAttribute('aria-hidden', 'true');
    host.prepend(this.canvas);
    this.scene = new THREE.Scene();
    addLights(this.scene);
    this.camera = new THREE.PerspectiveCamera(32, 16 / 9, 0.1, 200);
    this.groundMaterial = new THREE.MeshStandardMaterial({ color: '#9CCB86', roughness: 1 });
    this.ground = new THREE.Mesh(new THREE.CircleGeometry(70, 48), this.groundMaterial);
    this.ground.rotation.x = -Math.PI / 2;
    this.scene.add(this.ground);
    this.actors = new Map();
    this.film = null;
    this.starts = [];
    this.duration = 0;
    this.time = 0;
    this.playing = false;
    this.last = 0;
    this.observer = new ResizeObserver(() => this.resize());
    this.observer.observe(host);
    this.resize();
  }

  resize() {
    const width = Math.max(1, this.host.clientWidth);
    const height = Math.max(1, this.host.clientHeight);
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
    this.draw();
  }

  /** Loads a film. `subjects` maps each cast id to what plays it (`subjectOf` an asset). */
  load(film, subjects, catalog) {
    for (const actor of this.actors.values()) { this.scene.remove(actor.figure.root); actor.figure.dispose(); }
    this.actors.clear();
    this.film = film;
    this.subjects = subjects;
    this.catalog = catalog;
    this.starts = [];
    this.duration = 0;
    for (const shot of film?.shots || []) { this.starts.push(this.duration); this.duration += shot.seconds; }
    this.pause();
    this.seek(0);
  }

  /** One performer of a cast member; built on first use and kept for the rest of the film. */
  actor(cast, expression, slot) {
    const key = `${cast}|${expression}|${slot}`;
    let actor = this.actors.get(key);
    if (actor) return actor;
    const subject = this.subjects.get(cast);
    if (!subject) return null;
    let figure;
    if (subject.look) {
      figure = buildFigure({ ...subject.look, expression: expression || subject.look.expression }, this.catalog, { held: subject.held });
    } else {
      // A cue places an object by the middle of its base, wherever its own pieces were
      // drawn: a cloud modelled two units up still sits exactly where the script puts it.
      const built = buildModel(subject.model);
      const centre = built.bounds.getCenter(new THREE.Vector3());
      built.root.position.set(-centre.x, -built.bounds.min.y, -centre.z);
      const holder = new THREE.Group();
      holder.add(built.root);
      figure = { root: holder, pose() {}, dispose: built.dispose };
    }
    actor = { figure, look: subject.look || null };
    this.scene.add(figure.root);
    this.actors.set(key, actor);
    return actor;
  }

  shotAt(time) {
    let index = 0;
    while (index < this.starts.length - 1 && time >= this.starts[index + 1]) index += 1;
    return index;
  }

  draw() {
    const film = this.film;
    for (const actor of this.actors.values()) actor.figure.root.visible = false;
    if (!film?.shots.length) { this.renderer.setClearColor('#F3ECD8'); this.ground.visible = false; this.renderer.render(this.scene, this.camera); return; }
    const index = this.shotAt(this.time);
    const shot = film.shots[index];
    const progress = clamp01((this.time - this.starts[index]) / shot.seconds);

    const backdrop = BACKDROPS[shot.backdrop] || BACKDROPS.day;
    this.renderer.setClearColor(backdrop.sky);
    this.ground.visible = !!backdrop.ground;
    if (backdrop.ground) this.groundMaterial.color.set(backdrop.ground);

    const seen = new Map();
    for (const cue of shot.cues) {
      const nth = seen.get(cue.cast) || 0;
      seen.set(cue.cast, nth + 1);
      const copies = Math.max(1, cue.copies || 1);
      const to = cue.to || cue.from;
      const ease = EASES[cue.ease] || EASES.in_out;
      const travel = Math.hypot(to.at[0] - cue.from.at[0], to.at[2] - cue.from.at[2]);
      for (let copy = 0; copy < copies; copy += 1) {
        const actor = this.actor(cue.cast, cue.expression, `${nth}:${copy}`);
        if (!actor) continue;
        // Copies set off one after another, so a dozen drops read as a stream, not a block.
        const own = copies > 1 ? clamp01(progress * 1.5 - scatter(copy, 1) * 0.5) : progress;
        const p = ease(own);
        const offset = copies > 1 ? cue.spread.map((reach, axis) => (scatter(copy, axis + 2) - 0.5) * 2 * reach) : [0, 0, 0];
        const root = actor.figure.root;
        root.position.set(lerp(cue.from.at[0], to.at[0], p) + offset[0], lerp(cue.from.at[1], to.at[1], p) + offset[1], lerp(cue.from.at[2], to.at[2], p) + offset[2]);
        const scale = lerp(cue.from.scale, to.scale, p);
        root.scale.setScalar(Math.max(scale, 0.0001));
        root.visible = scale > 0.01;
        let turn = cue.turn || 0;
        if (actor.look) {
          const walking = travel > 0.4 && own > 0 && own < 1;
          // Someone crossing the stage faces where they are going unless the script says otherwise.
          if (walking && !cue.turn && Math.abs(to.at[0] - cue.from.at[0]) > 0.4) turn = to.at[0] > cue.from.at[0] ? 65 : -65;
          const base = poseOf(cue.pose || actor.look.pose || 'idle');
          actor.figure.pose(movePose(base, cue.motion || (walking ? 'walk' : 'breathe'), this.time + copy * 0.37));
        }
        root.rotation.y = turn * DEG;
      }
    }

    const camera = shot.camera || {};
    const target = camera.at || [0, 1.5, 0];
    const end = camera.to || target;
    const drift = EASES.in_out(progress);
    place(this.camera, target.map((value, axis) => lerp(value, end[axis], drift)), FRAMES[camera.frame] || FRAMES.wide, camera.angle || 0, 7);
    this.renderer.render(this.scene, this.camera);
  }

  seek(time) {
    this.time = Math.max(0, Math.min(this.duration, time));
    this.draw();
    this.onTime(this.time, this.playing);
  }

  play() {
    if (!this.film || this.playing) return;
    if (this.time >= this.duration - 0.01) this.time = 0;
    this.playing = true;
    this.last = 0;
    requestAnimationFrame((now) => this.frame(now));
    this.onTime(this.time, true);
  }

  pause() {
    this.playing = false;
    this.onTime?.(this.time, false);
  }

  frame(now) {
    if (!this.playing) return;
    const dt = this.last ? Math.min(0.1, (now - this.last) / 1000) : 0;
    this.last = now;
    this.time = Math.min(this.duration, this.time + dt);
    this.draw();
    if (this.time >= this.duration) this.playing = false;
    this.onTime(this.time, this.playing);
    if (this.playing) requestAnimationFrame((next) => this.frame(next));
  }
}

/* ---------- page ---------- */

const LENGTHS = [15, 30, 45, 60];
const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;
const filmOf = () => state.film.asset?.film || null;
const films = () => state.catalog.filter((view) => view.asset.film).map((view) => view.asset);

let player = null;
let screen = null;
// The parts of the screen that change while a film plays; updated in place, never re-rendered.
const live = { caption: null, time: null, fill: null, toggle: null, shots: [], rows: [] };

function onTime(time, playing) {
  const film = filmOf();
  if (!film || !player) return;
  const index = player.shotAt(time);
  const caption = film.shots[index]?.caption || '';
  if (live.caption && live.caption.textContent !== caption) { live.caption.textContent = caption; live.caption.hidden = !caption; }
  if (live.time) live.time.textContent = t('film.time', { now: clock(time), total: clock(player.duration) });
  if (live.fill) live.fill.style.setProperty('width', `${player.duration ? (time / player.duration) * 100 : 0}%`);
  if (live.toggle && live.toggle.dataset.playing !== String(playing)) {
    live.toggle.dataset.playing = String(playing);
    live.toggle.replaceChildren(icon(playing ? 'pause' : 'play', 22));
    live.toggle.setAttribute('aria-label', t(playing ? 'film.pause' : 'film.play'));
    live.toggle.setAttribute('title', t(playing ? 'film.pause' : 'film.play'));
  }
  [...live.shots, ...live.rows].forEach((element, at) => {
    const current = at % film.shots.length === index;
    if (current) element.setAttribute('aria-current', 'true'); else element.removeAttribute('aria-current');
  });
}

/** The cast of the open film as subjects the player can build. */
function loadFilm() {
  const film = filmOf();
  const subjects = new Map();
  for (const member of film?.cast || []) {
    const subject = subjectOf(state.catalog.find((view) => view.asset.id === member.asset_id)?.asset);
    if (subject) subjects.set(member.id, subject);
  }
  player?.load(film, subjects, wardrobe.catalog);
}

/** The screen and its player are made once: a WebGL context is not something to recreate per render. */
function ensureScreen() {
  if (screen) return;
  live.caption = h('p', { class: 'film-caption', hidden: true });
  screen = h('div', { class: 'film-screen' }, live.caption);
  try { player = new FilmPlayer(screen, { onTime }); } catch (error) { console.error(error); player = null; }
}

function renderScreen() {
  const root = clear($('#film'));
  if (state.mode !== 'film') return;
  const asset = state.film.asset;
  const film = filmOf();
  ensureScreen();
  screen.querySelector('.film-empty')?.remove();
  live.caption.hidden = true;
  live.caption.textContent = '';
  if (!film || !player) {
    add(screen, h('div', { class: 'film-empty' },
      h('h1', { text: t(player ? 'film.empty' : 'studio.no_webgl') }),
      player ? h('p', { text: t('film.empty_body') }) : null));
  }
  live.toggle = h('button', { class: 'btn btn-primary btn-icon film-toggle', type: 'button', disabled: !film, 'aria-label': t('film.play'), title: t('film.play'), dataset: { playing: 'false' }, onClick: () => run('film.toggle') }, icon('play', 22));
  live.time = h('span', { class: 'film-time', text: t('film.time', { now: clock(0), total: clock(0) }) });
  live.fill = h('span', { class: 'film-fill' });
  let start = 0;
  live.shots = (film?.shots || []).map((shot, index) => {
    const from = start;
    start += shot.seconds;
    const label = t('film.shot_label', { n: index + 1, from: clock(from), to: clock(start), caption: shot.caption });
    return h('button', { class: 'film-shot', type: 'button', style: { 'flex-grow': String(shot.seconds) }, 'aria-label': label, title: label, onClick: () => run('film.seek', from) }, String(index + 1));
  });
  add(root,
    h('div', { class: 'film-stage' }, screen),
    h('div', { class: 'film-bar', role: 'group', 'aria-label': t('film.controls') },
      live.toggle,
      h('button', { class: 'btn btn-light btn-icon', type: 'button', disabled: !film, 'aria-label': t('film.restart'), title: t('film.restart'), onClick: () => run('film.seek', 0) }, icon('restart', 20)),
      live.time,
      h('div', { class: 'film-track' }, h('div', { class: 'film-shots' }, live.shots), h('span', { class: 'film-progress', 'aria-hidden': 'true' }, live.fill))));

  loadFilm();
  if (asset) onTime(0, false);
}

/** A rule's detail is written for the model, in English; the numbers in it are all the page needs. */
function issueText(issue) {
  const [a = '', b = ''] = issue.detail.match(/\d+(\.\d+)?/g) || [];
  return t(`issue.${issue.code}`, { detail: issue.detail, a, b });
}

function ideaForm() {
  const draft = state.film;
  const llm = state.llm;
  const ready = !!llm.status?.ready;
  const ideaId = uid('idea');
  const idea = h('textarea', { id: ideaId, rows: 3, maxlength: 600, value: draft.idea, placeholder: t('film.idea_placeholder'), onInput: () => { draft.idea = idea.value; } });
  const needIdea = () => { if (draft.idea.trim()) return false; idea.setAttribute('aria-invalid', 'true'); idea.focus(); return true; };
  const answer = h('textarea', { rows: 5, class: 'mono', spellcheck: 'false', value: draft.answer, placeholder: '{ "title": "...", "cast": [], "shots": [] }', 'aria-label': t('film.answer'), onInput: () => { draft.answer = answer.value; } });
  const manual = h('details', { class: 'fold', open: state.folds.has('film.manual') || !ready },
    h('summary', { class: 'fold-head' }, h('span', { text: t('film.manual') }), icon('chevron', 18)),
    h('div', { class: 'fold-body' },
      h('p', { class: 'hint', text: t('film.manual_hint') }),
      h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => { if (!needIdea()) run('film.prompt'); } }, icon('copy', 18), h('span', { text: t('recipe.copy_prompt') })),
      draft.prompt ? h('details', {}, h('summary', { class: 'hint', text: t('recipe.show_prompt') }), h('textarea', { rows: 6, class: 'mono', readonly: true, value: draft.prompt, 'aria-label': t('recipe.show_prompt') })) : null,
      h('div', { class: 'field' }, h('span', { class: 'label', text: t('film.answer') }), answer),
      h('button', { class: `btn ${ready ? 'btn-secondary' : 'btn-primary'}`, type: 'button', onClick: () => run('film.paste') }, icon('plus', 18), h('span', { text: t('film.make_from_script') }))));
  manual.addEventListener('toggle', () => { if (manual.open) state.folds.add('film.manual'); else state.folds.delete('film.manual'); });
  return h('section', { class: 'film-form', 'aria-labelledby': 'film-form-title' },
    h('h3', { class: 'section-title', id: 'film-form-title', text: t('film.new') }),
    h('div', { class: 'field' }, h('label', { for: ideaId, text: t('film.idea') }), idea, h('p', { class: 'hint', text: t('film.idea_hint') })),
    h('div', { class: 'field' }, h('span', { class: 'label', id: 'film-length', text: t('film.length') }),
      h('div', { class: 'seg', role: 'group', 'aria-labelledby': 'film-length' }, LENGTHS.map((seconds) => h('button', { class: 'seg-item', type: 'button', 'aria-pressed': String(draft.seconds === seconds), onClick: () => { draft.seconds = seconds; emit('film-panel'); } }, t('film.seconds', { n: seconds }))))),
    ready
      ? h('button', { class: 'btn btn-primary btn-wide', type: 'button', disabled: draft.busy, onClick: () => { if (!needIdea()) run('film.create'); } }, icon('play_animation', 18), h('span', { text: t(draft.busy ? 'film.writing' : 'film.write', { model: llm.status.model || t('llm.no_model') }) }))
      : h('p', { class: 'hint', text: t('film.no_model') }),
    ready ? null : h('button', { class: 'btn btn-secondary btn-wide', type: 'button', onClick: () => run('recipe.open', '') }, icon('generate', 18), h('span', { text: t('film.connect') })),
    h('p', { class: 'llm-note', role: 'status', 'aria-busy': String(draft.busy) }, draft.note ? h('span', { text: draft.note }) : null),
    draft.issues.length ? h('ul', { class: 'issues' }, draft.issues.slice(0, 8).map((issue) => h('li', { class: 'issue is-error' }, icon('error', 18), h('span', { class: 'row-main' }, h('strong', { text: issueText(issue) }), h('span', { class: 'muted', text: issue.field }))))) : null,
    manual);
}

function script() {
  const asset = state.film.asset;
  const film = filmOf();
  if (!film) return null;
  let start = 0;
  live.rows = [];
  const rows = film.shots.map((shot, index) => {
    const from = start;
    start += shot.seconds;
    const row = h('button', { class: 'script-shot', type: 'button', onClick: () => run('film.seek', from) },
      h('span', { class: 'script-time', text: clock(from) }),
      h('span', { class: 'script-text' }, h('strong', { text: shot.caption || t('film.no_caption') }), shot.picture ? h('span', { class: 'muted', text: shot.picture }) : null));
    live.rows.push(row);
    return h('li', {}, row);
  });
  const cast = film.cast.map((member) => state.catalog.find((view) => view.asset.id === member.asset_id)?.asset).filter(Boolean);
  return [
    h('section', { class: 'film-script', 'aria-labelledby': 'film-script-title' },
      h('h3', { class: 'section-title', id: 'film-script-title', text: t('film.script') }),
      h('p', { class: 'script-title', text: asset.name }),
      film.logline ? h('p', { class: 'script-logline', text: film.logline }) : null,
      h('p', { class: 'hint', text: t('film.script_meta', { seconds: Math.round(start), shots: film.shots.length, author: asset.author }) }),
      h('ol', { class: 'script-shots' }, rows)),
    h('section', { 'aria-labelledby': 'film-cast-title' },
      h('h3', { class: 'section-title', id: 'film-cast-title', text: t('film.cast') }),
      h('ul', { class: 'cast-list' }, cast.map((member) => h('li', {}, h('button', { class: 'cast-member', type: 'button', title: t('library.open_asset', { name: member.name }), onClick: () => run('asset.open', member.id).then(() => run('mode.set', 'assets')) },
        h('span', { class: 'cast-art' }, assetArt(member)), h('span', { class: 'cast-name', text: member.name }))))),
      h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('film.delete') }, icon('trash', 18), h('span', { text: t('film.delete') }))),
  ];
}

function renderPanel() {
  if (state.mode !== 'film') return;
  const root = $('#panel');
  const scroll = root.scrollTop;
  clear(root);
  root.setAttribute('aria-labelledby', 'panel-title');
  root.dataset.rail = 'film';
  const saved = films();
  add(root, h('div', { class: 'panel-body' },
    h('h2', { class: 'panel-title', id: 'panel-title', text: t('rail.film') }),
    ideaForm(),
    script(),
    saved.length ? h('section', { 'aria-labelledby': 'film-saved-title' },
      h('h3', { class: 'section-title', id: 'film-saved-title', text: t('film.saved') }),
      h('ul', { class: 'rows' }, saved.map((asset) => h('li', {}, h('button', { class: `row row-button${state.film.asset?.id === asset.id ? ' is-selected' : ''}`, type: 'button', 'aria-pressed': String(state.film.asset?.id === asset.id), onClick: () => run('film.open', asset.id) },
        icon('play_animation', 20),
        h('span', { class: 'row-main' }, h('strong', { text: asset.name }), h('span', { class: 'muted', text: t('film.saved_meta', { seconds: Math.round(asset.film.shots.reduce((sum, shot) => sum + shot.seconds, 0)), shots: asset.film.shots.length }) }))))))) : null));
  root.scrollTop = scroll;
  if (player) onTime(player.time, player.playing);
}

async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { return false; }
}

function readObject(text) {
  const from = text.indexOf('{');
  const to = text.lastIndexOf('}');
  if (from < 0 || to <= from) return null;
  try { return JSON.parse(text.slice(from, to + 1)); } catch { return null; }
}

export function filmActions({ guarded }) {
  const adopt = async (saved) => {
    await refreshLibrary();
    state.film.asset = saved.asset;
    state.film.issues = [];
    emit('film');
    if (!reducedMotion()) player?.play();
  };
  const failed = (error, model) => {
    sound('error');
    if (error.code === 'validation_failed') {
      state.film.issues = error.issues;
      state.film.note = t(model ? 'film.gave_up' : 'film.script_rejected', { model });
    } else if (error.code === 'provider_failed') {
      state.film.note = t('llm.failed', { model, reason: error.message });
    } else {
      state.film.note = '';
      toastError(error);
    }
  };
  return {
    'film.open': (id) => guarded(async () => {
      const found = state.catalog.find((view) => view.asset.id === id)?.asset || (await api.get(`/assets/${id}`)).asset;
      state.film.asset = found;
      if (state.mode !== 'film') await run('mode.set', 'film'); else emit('film');
    }),
    'film.toggle': () => { if (!player) return; if (player.playing) player.pause(); else player.play(); },
    'film.seek': (time) => { player?.seek(time); },
    'film.step': (direction) => {
      if (!player?.film) return;
      const at = Math.max(0, Math.min(player.starts.length - 1, player.shotAt(player.time) + direction));
      player.seek(player.starts[at]);
    },
    'film.create': async () => {
      const draft = state.film;
      const model = state.llm.status?.model;
      if (draft.busy) return;
      if (!model) { draft.note = t('llm.choose_model'); run('recipe.open', ''); return; }
      Object.assign(draft, { busy: true, issues: [], note: t('film.asking', { model }) });
      emit('film-panel');
      try {
        const written = await api.post('/llm/films', { idea: draft.idea, seconds: draft.seconds });
        draft.note = t(written.attempts > 1 ? 'film.done_corrected' : 'film.done', { model: written.model, name: written.asset.name, attempts: written.attempts });
        draft.busy = false;
        sound('save');
        await adopt(written);
      } catch (error) {
        failed(error, model);
      }
      draft.busy = false;
      emit('film-panel');
    },
    'film.prompt': () => guarded(async () => {
      const { prompt } = await api.get('/films/prompt', { idea: state.film.idea, seconds: state.film.seconds });
      state.film.prompt = prompt;
      const copied = await copyText(prompt);
      toast(t(copied ? 'recipe.prompt_copied' : 'recipe.copy_by_hand'), copied ? 'success' : 'info');
      state.folds.add('film.manual');
      emit('film-panel');
    }),
    'film.paste': async () => {
      const draft = state.film;
      const written = readObject(draft.answer);
      draft.issues = [];
      if (!written) { draft.note = t('recipe.not_json'); sound('error'); emit('film-panel'); return; }
      if (!written.brief && draft.idea) written.brief = draft.idea;
      try {
        const saved = await api.post('/films', written);
        draft.answer = '';
        draft.note = t('film.done_by_hand', { name: saved.asset.name });
        await adopt(saved);
      } catch (error) {
        failed(error, '');
      }
      emit('film-panel');
    },
    'film.delete': () => guarded(async () => {
      const asset = state.film.asset;
      if (!asset || !(await confirmDialog({ title: t('delete.title', { name: asset.name }), body: t('film.delete_body'), confirmLabel: t('delete.confirm'), danger: true }))) return;
      player?.pause();
      await api.delete(`/assets/${asset.id}`);
      state.film.asset = null;
      await refreshLibrary();
      emit('film');
      toast(t('toast.deleted', { name: asset.name }), 'success');
    }),
  };
}

export function initFilm() {
  on(['mode', 'film', 'lang'], () => { if (state.mode !== 'film') player?.pause(); renderScreen(); renderPanel(); });
  on(['film-panel', 'panel'], renderPanel);
  // A cast member may have been edited in the meantime: rebuild the performers.
  on('assets', () => { if (state.mode === 'film') { const time = player?.time || 0; loadFilm(); player?.seek(time); renderPanel(); } });
}
