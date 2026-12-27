// Films: the page where an idea becomes a script and the script plays as a silent
// film, performed by the library's own figures and objects. Two parts live here: the
// player, which only knows a film and the subjects that act in it, and the page around
// it (idea form, script, cast, telemetry, saved films). The world the film plays in is
// in film-stage.js.

import * as THREE from '../vendor/three/three.module.js';
import { h, add, clear, $, uid } from './dom.js';
import { icon } from './icons.js';
import { t } from './i18n.js';
import { api } from './api.js';
import { state, on, emit, run, refreshLibrary } from './store.js';
import { toast, toastError, confirmDialog } from './dialogs.js';
import { buildFigure, buildModel, poseOf, mixPose, movePose } from './figure.js';
import { place } from './studio.js';
import { FilmWorld } from './film-stage.js';
import { wardrobe, subjectOf, assetArt } from './wardrobe.js';
import { play as sound } from './sound.js';

const DEG = Math.PI / 180;
const TAU = Math.PI * 2;
const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

// How far back the camera stands for each framing.
const FRAMES = { wide: 13, medium: 9, close: 5 };
// How much of the picture's height a line of text takes from the bottom: the camera
// aims that much lower, so the action sits above the words instead of behind them.
const CAPTION_ROOM = 0.085;
// The height of the picture at distance 1, for the camera's field of view.
const VIEW_HEIGHT = 2 * Math.tan(16 * (Math.PI / 180));
const EASES = {
  linear: (p) => p,
  in: (p) => p * p,
  out: (p) => 1 - (1 - p) ** 2,
  in_out: (p) => (p < 0.5 ? 2 * p * p : 1 - ((-2 * p + 2) ** 2) / 2),
  // Goes a little past the end and settles back: how things pop into place.
  back: (p) => 1 + 2.70158 * (p - 1) ** 3 + 1.70158 * (p - 1) ** 2,
  bounce: (p) => {
    const [n, d] = [7.5625, 2.75];
    if (p < 1 / d) return n * p * p;
    if (p < 2 / d) return n * (p - 1.5 / d) ** 2 + 0.75;
    if (p < 2.5 / d) return n * (p - 2.25 / d) ** 2 + 0.9375;
    return n * (p - 2.625 / d) ** 2 + 0.984375;
  },
};
// Motions that move the whole thing rather than its limbs, so anything can have them.
const WHOLE_BODY = new Set(['float', 'spin', 'sway', 'pulse', 'shake', 'hop', 'flicker']);
const FADE_SECONDS = 0.35;
// A film of this many shots or fewer has everyone built before the first frame; a longer
// one builds its performers as their shots come, and lets go of those it is not using
// once it holds more than KEEP_PERFORMERS.
const PREBUILD_SHOTS = 40;
const KEEP_PERFORMERS = 70;
// How long a chapter's title stays on screen when the chapter starts.
const CHAPTER_TITLE_SECONDS = 2.8;
const clamp01 = (value) => Math.max(0, Math.min(1, value));
const lerp = (a, b, p) => a + (b - a) * p;
const smooth = (p) => p * p * (3 - 2 * p);
/** A fixed pseudo-random number in 0..1 for a copy: the same film always looks the same. */
const scatter = (index, salt) => { const x = Math.sin(index * 127.1 + salt * 311.7) * 43758.5453; return x - Math.floor(x); };
/** Hands control back to the browser without waiting for a timer, which a hidden tab slows to a crawl. */
const breathe = () => new Promise((resolve) => { const channel = new MessageChannel(); channel.port1.onmessage = resolve; channel.port2.postMessage(0); });
/** The size in bytes of what a data URL holds. */
const dataBytes = (url) => Math.round((url.length - url.indexOf(',') - 1) * 0.75);

/** An encoder this browser has, preferring constant quality so the size reflects the picture. */
async function pickEncoder(width, height, fps) {
  if (typeof VideoEncoder === 'undefined' || typeof VideoFrame === 'undefined') return null;
  const bitrate = 8_000_000;
  for (const [codec, label, key, quantizer] of [['avc1.640028', 'H.264', 'avc', 28], ['avc1.42E028', 'H.264', 'avc', 28], ['vp09.00.40.08', 'VP9', 'vp9', 34], ['vp8', 'VP8', null, 0]]) {
    for (const mode of key ? ['quantizer', 'variable'] : ['variable']) {
      const config = { codec, width, height, framerate: fps, bitrateMode: mode, latencyMode: 'quality', ...(mode === 'variable' ? { bitrate } : {}) };
      try {
        if ((await VideoEncoder.isConfigSupported(config)).supported) {
          const fixed = mode === 'quantizer';
          return { config, label, codec, mode, quantizer: fixed ? quantizer : null, bitrate: fixed ? null : bitrate, frame: fixed ? { [key]: { quantizer } } : {} };
        }
      } catch { /* this browser does not know the configuration: try the next */ }
    }
  }
  return null;
}

/* ---------- player ---------- */

export class FilmPlayer {
  constructor(host, { onTime, onStop }) {
    this.host = host;
    this.onTime = onTime;
    this.onStop = onStop || (() => {});
    this.renderer = new THREE.WebGLRenderer({ antialias: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    this.canvas = this.renderer.domElement;
    this.canvas.className = 'film-canvas';
    this.canvas.setAttribute('aria-hidden', 'true');
    // The dark sheet a fade pulls over the picture.
    this.shade = h('div', { class: 'film-shade', 'aria-hidden': 'true' });
    host.prepend(this.canvas, this.shade);
    this.scene = new THREE.Scene();
    this.world = new FilmWorld(this.scene);
    this.camera = new THREE.PerspectiveCamera(32, 16 / 9, 0.1, 700);
    this.actors = new Map();
    this.onStage = new Set();
    this.shown = -1;
    this.film = null;
    this.starts = [];
    this.duration = 0;
    this.time = 0;
    this.playing = false;
    this.last = 0;
    this.frames = [];
    this.work = [];
    this.built = { ms: 0, actors: 0 };
    this.observer = new ResizeObserver(() => { if (!this.measuring) this.resize(); });
    this.observer.observe(host);
    this.resize();
  }

  resize() {
    const width = Math.max(1, this.host.clientWidth);
    const height = Math.max(1, this.host.clientHeight);
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
    this.draw();
  }

  /** Loads a film. `subjects` maps each cast id to what plays it (`subjectOf` an asset). */
  load(film, subjects, catalog) {
    for (const actor of this.actors.values()) { this.scene.remove(actor.root); actor.dispose(); }
    this.actors.clear();
    this.onStage = new Set();
    this.shown = -1;
    this.film = film;
    this.subjects = subjects;
    this.catalog = catalog;
    this.limbMotions = new Set((catalog?.motions || []).map((motion) => motion.id));
    this.sizes = new Map((film?.cast || []).map((member) => [member.id, member.size || 0]));
    this.starts = [];
    this.duration = 0;
    for (const shot of film?.shots || []) { this.starts.push(this.duration); this.duration += shot.seconds; }
    // In a short film everyone is built before the first frame, so nothing hitches when
    // a shot starts. A long film would hold hundreds of figures at once that way.
    const started = performance.now();
    const shots = film?.shots || [];
    if (shots.length <= PREBUILD_SHOTS) for (const shot of shots) this.eachPerformer(shot, (cue, nth, copy) => this.actor(cue.cast, cue.expression, `${nth}:${copy}`));
    this.built = { ms: Math.round(performance.now() - started), actors: this.actors.size };
    this.frames = [];
    this.pause();
    this.seek(0);
  }

  eachPerformer(shot, visit) {
    const seen = new Map();
    for (const cue of shot.cues) {
      const nth = seen.get(cue.cast) || 0;
      seen.set(cue.cast, nth + 1);
      for (let copy = 0; copy < Math.max(1, cue.copies || 1); copy += 1) visit(cue, nth, copy);
    }
  }

  /** One performer of a cast member, brought to the size the film gives it. */
  actor(cast, expression, slot) {
    const key = `${cast}|${expression}|${slot}`;
    let actor = this.actors.get(key);
    if (actor) return actor;
    const subject = this.subjects.get(cast);
    if (!subject) return null;
    const size = this.sizes.get(cast) || 0;
    const root = new THREE.Group();
    const fitted = new THREE.Group();
    root.add(fitted);
    let figure = null;
    let tall;
    let dispose;
    if (subject.look) {
      figure = buildFigure({ ...subject.look, expression: expression || subject.look.expression }, this.catalog, { held: subject.held });
      // A figure is drawn two units tall; its size is its height.
      fitted.scale.setScalar(size ? size / 2 : 1);
      fitted.add(figure.root);
      tall = size || 2;
      dispose = figure.dispose;
    } else {
      // An object is placed by the middle of its base and scaled so its longest side is
      // its size, whatever size and place its own pieces were drawn at.
      const built = buildModel(subject.model);
      const drawn = built.bounds.getSize(new THREE.Vector3());
      const centre = built.bounds.getCenter(new THREE.Vector3());
      const fit = size ? size / (Math.max(drawn.x, drawn.y, drawn.z) || 1) : 1;
      built.root.position.set(-centre.x, -built.bounds.min.y, -centre.z);
      fitted.scale.setScalar(fit);
      fitted.add(built.root);
      tall = drawn.y * fit;
      dispose = built.dispose;
    }
    root.traverse((node) => { if (node.isMesh) node.castShadow = true; });
    root.visible = false;
    actor = { root, figure, look: subject.look || null, tall: Math.max(0.05, tall), dispose };
    this.actors.set(key, actor);
    return actor;
  }

  /** The chapter playing at `time` and when it began, or null in a film without chapters. */
  chapterAt(time) {
    const chapters = this.film?.chapters || [];
    if (!chapters.length) return null;
    const shot = this.shotAt(time);
    let index = 0;
    while (index < chapters.length - 1 && shot >= chapters[index + 1].shot) index += 1;
    return { index, title: chapters[index].title, start: this.starts[chapters[index].shot] || 0 };
  }

  shotAt(time) {
    let index = 0;
    while (index < this.starts.length - 1 && time >= this.starts[index + 1]) index += 1;
    return index;
  }

  /** How dark the picture is at `time`: the film opens from dark, and so does a shot that fades in. */
  darkness(time) {
    let dark = 1 - clamp01(time / FADE_SECONDS);
    this.film.shots.forEach((shot, index) => {
      if (index && shot.transition === 'fade') dark = Math.max(dark, 1 - clamp01(Math.abs(time - this.starts[index]) / FADE_SECONDS));
    });
    return dark;
  }

  performCue(shot, cue, nth, copy, progress, focus) {
    const actor = this.actor(cue.cast, cue.expression, `${nth}:${copy}`);
    if (!actor) return null;
    const copies = Math.max(1, cue.copies || 1);
    const to = cue.to || cue.from;
    const start = clamp01(cue.start || 0);
    const end = cue.end > start ? Math.min(1, cue.end) : 1;
    const window = clamp01((progress - start) / (end - start));
    // Copies set off one after another, so a dozen drops read as a stream, not a block.
    const own = copies > 1 ? clamp01(window * 1.5 - scatter(copy, 1) * 0.5) : window;
    const ease = EASES[cue.ease] || EASES.in_out;
    const p = ease(own);
    const phase = scatter(copy + nth * 31, 9) * TAU;
    const offset = copies > 1 ? cue.spread.map((reach, axis) => (scatter(copy, axis + 2) - 0.5) * 2 * reach) : [0, 0, 0];
    const at = [0, 1, 2].map((axis) => lerp(cue.from.at[axis], to.at[axis], p) + offset[axis]);
    // Something that appears pops a little past its size and settles, unless the script chose an ease.
    const grows = to.scale > cue.from.scale && cue.from.scale < 0.05 && !cue.ease;
    let scale = lerp(cue.from.scale, to.scale, grows ? EASES.back(own) : p);
    let [stretchY, stretchXZ] = [1, 1];
    let [turn, lean] = [cue.turn || 0, 0];
    const tall = actor.tall;
    const time = this.time;
    const travel = Math.hypot(to.at[0] - cue.from.at[0], to.at[2] - cue.from.at[2]);
    const moving = own > 0 && own < 1;

    if (actor.look) {
      const limbs = this.limbMotions.has(cue.motion) ? cue.motion : '';
      const hops = limbs === 'hop';
      const rest = poseOf(cue.pose || actor.look.pose || 'idle');
      const alive = movePose(rest, limbs || 'breathe', time + phase);
      const walking = travel > 0.4 && moving;
      // Seconds since it arrived, for easing out of the walk into its pose.
      const arrived = travel > 0.4 && own >= 1 ? smooth(clamp01(((progress - end) * shot.seconds) / 0.3)) : 1;
      const stride = cue.pose === 'run' ? 'run' : 'walk';
      let pose = alive;
      if (walking && hops) pose = movePose(rest, 'hop', time + phase);
      else if (walking) pose = movePose(poseOf(stride), 'walk', (time + phase) * (stride === 'run' ? 1.6 : 1));
      else if (arrived < 1 && !hops) pose = mixPose(poseOf(stride), alive, arrived);
      if (!walking && !limbs) {
        // Someone standing still is still presenting: the head goes to what the shot is
        // about and comes back to the viewer, and the hands keep a little time.
        const beat = time + phase;
        const toward = focus == null ? 0 : Math.max(-38, Math.min(38, (focus - at[0]) * 11));
        const glance = 0.5 + 0.5 * Math.sin(beat * 0.8);
        pose = { ...pose, head: [pose.head[0] + 3 * Math.sin(beat * 1.9), Math.max(-48, Math.min(48, pose.head[1] + toward * glance)), pose.head[2]], spine: [pose.spine[0], pose.spine[1] + toward * 0.15 * glance, pose.spine[2]], armL: [pose.armL[0], pose.armL[1], pose.armL[2], pose.armL[3] + 7 * Math.sin(beat * 1.3)], armR: [pose.armR[0], pose.armR[1], pose.armR[2], pose.armR[3] + 7 * Math.sin(beat * 1.1 + 1)] };
      }
      actor.figure.pose(pose);
      // Someone crossing the stage faces where they are going, then turns to the script's facing.
      const sideways = to.at[0] - cue.from.at[0];
      if (!cue.turn && Math.abs(sideways) > 0.4 && (walking || arrived < 1)) turn = (sideways > 0 ? 65 : -65) * (walking ? 1 : 1 - arrived);
      // Nobody stands perfectly still.
      if (!walking) turn += 2.5 * Math.sin(time * 0.6 + phase);
    } else if (moving) {
      // Something moving fast up or down stretches along its path and keeps its volume.
      const ahead = ease(clamp01(own + 0.02));
      const speed = Math.abs((to.at[1] - cue.from.at[1]) * (ahead - p)) / (0.02 * shot.seconds * (end - start));
      stretchY = 1 + Math.min(0.22, speed / (tall * 9 + 1));
      stretchXZ = 1 / Math.sqrt(stretchY);
    }

    if (WHOLE_BODY.has(cue.motion) && !(actor.look && this.limbMotions.has(cue.motion))) {
      const beat = time + phase;
      if (cue.motion === 'float') { at[1] += 0.07 * tall * Math.sin(beat * 1.7); lean = 0.04 * Math.sin(beat * 1.1); }
      else if (cue.motion === 'spin') turn += (beat * 80) % 360;
      else if (cue.motion === 'sway') lean = 0.09 * Math.sin(beat * 1.5);
      else if (cue.motion === 'pulse') scale *= 1 + 0.07 * Math.sin(beat * 3.2);
      else if (cue.motion === 'shake') { at[0] += 0.02 * tall * Math.sin(beat * 41); lean = 0.03 * Math.sin(beat * 37); }
      else if (cue.motion === 'flicker') { scale *= 1 + 0.06 * Math.sin(beat * 17) + 0.04 * Math.sin(beat * 29); lean = 0.03 * Math.sin(beat * 23); }
      else if (cue.motion === 'hop') {
        // Up and down on a bounce, squashing as it lands.
        const up = Math.abs(Math.sin((beat * Math.PI) / 0.7));
        at[1] += 0.3 * tall * up;
        stretchY *= 0.9 + 0.2 * up;
        stretchXZ = 1 / Math.sqrt(stretchY);
      }
    }

    const root = actor.root;
    root.position.set(at[0], at[1], at[2]);
    root.scale.set(Math.max(scale * stretchXZ, 0.0001), Math.max(scale * stretchY, 0.0001), Math.max(scale * stretchXZ, 0.0001));
    root.rotation.set(0, turn * DEG, lean);
    root.visible = scale > 0.01;
    return actor;
  }

  draw() {
    const film = this.film;
    const index = film?.shots.length ? this.shotAt(this.time) : -1;
    const shot = index < 0 ? { backdrop: 'day', cues: [], seconds: 1 } : film.shots[index];
    const progress = index < 0 ? 0 : clamp01((this.time - this.starts[index]) / shot.seconds);
    this.world.show(shot);
    // Only who is in this shot is on the stage; everyone else is out of the scene, so a
    // film with a large cast costs no more per frame than its busiest shot.
    const staged = new Set();
    // What the shot is about: the first thing on screen that is not a figure.
    const subject = shot.cues.find((cue) => this.subjects?.get(cue.cast) && !this.subjects.get(cue.cast).look);
    const focus = subject ? (subject.to || subject.from).at[0] : null;
    this.eachPerformer(shot, (cue, nth, copy) => { const actor = this.performCue(shot, cue, nth, copy, progress, focus); if (actor) staged.add(actor); });
    for (const actor of this.onStage) if (!staged.has(actor)) this.scene.remove(actor.root);
    for (const actor of staged) if (!actor.root.parent) this.scene.add(actor.root);
    this.onStage = staged;
    if (index !== this.shown) {
      this.shown = index;
      if (this.actors.size > KEEP_PERFORMERS) for (const [key, actor] of this.actors) if (!staged.has(actor)) { actor.dispose(); this.actors.delete(key); }
    }

    const camera = shot.camera || {};
    const target = camera.at || [0, 1.5, 0];
    const end = camera.to || target;
    const drift = EASES.in_out(progress);
    // The camera is never locked off: it eases in a little and swings a degree or two.
    const distance = (FRAMES[camera.frame] || FRAMES.wide) * (camera.to ? 1 : 1 - 0.06 * progress);
    const swing = (camera.angle || 0) + 1.6 * Math.sin(this.time * 0.35 + index);
    const aim = target.map((value, axis) => lerp(value, end[axis], drift));
    if (shot.caption) aim[1] -= distance * VIEW_HEIGHT * CAPTION_ROOM;
    place(this.camera, aim, distance, swing, 7 + 0.5 * Math.sin(this.time * 0.27));
    this.world.tick(this.time, this.camera);
    this.shade.style.setProperty('opacity', index < 0 ? '0' : this.darkness(this.time).toFixed(3));
    this.renderer.render(this.scene, this.camera);
  }

  seek(time) {
    this.time = Math.max(0, Math.min(this.duration, time));
    this.draw();
    this.onTime(this.time, this.playing);
  }

  play() {
    if (!this.film || this.playing || this.measuring) return;
    if (this.time >= this.duration - 0.01) this.time = 0;
    this.playing = true;
    this.last = 0;
    this.frames = [];
    this.work = [];
    requestAnimationFrame((now) => this.frame(now));
    this.onTime(this.time, true);
  }

  pause() {
    const was = this.playing;
    this.playing = false;
    this.onTime?.(this.time, false);
    if (was) this.onStop(this.stats());
  }

  frame(now) {
    if (!this.playing) return;
    const dt = this.last ? Math.min(0.1, (now - this.last) / 1000) : 0;
    if (this.last && this.frames.length < 20000) this.frames.push(now - this.last);
    this.last = now;
    this.time = Math.min(this.duration, this.time + dt);
    const began = performance.now();
    this.draw();
    if (this.work.length < 20000) this.work.push(performance.now() - began);
    if (this.time >= this.duration) { this.playing = false; this.onStop(this.stats()); }
    this.onTime(this.time, this.playing);
    if (this.playing) requestAnimationFrame((next) => this.frame(next));
  }

  /** How the last stretch of playback went, and what it took to draw one frame. */
  stats() {
    const times = [...this.frames].sort((a, b) => a - b);
    const total = times.reduce((sum, ms) => sum + ms, 0);
    const round = (value) => Math.round(value * 10) / 10;
    const work = [...this.work].sort((a, b) => a - b);
    const info = this.renderer.info;
    const gl = this.renderer.getContext();
    const names = gl.getExtension('WEBGL_debug_renderer_info');
    const size = this.renderer.getDrawingBufferSize(new THREE.Vector2());
    const heap = performance.memory;
    return {
      frames: times.length,
      played_seconds: round(total / 1000),
      fps: times.length ? round(1000 / (total / times.length)) : 0,
      frame_ms_average: times.length ? round(total / times.length) : 0,
      frame_ms_p95: times.length ? round(times[Math.floor(times.length * 0.95)]) : 0,
      frame_ms_max: times.length ? round(times[times.length - 1]) : 0,
      // The time this page spent preparing and submitting one frame. The gap between
      // frames above also counts the browser's own pacing, which a side pane or a
      // background tab slows down, so this is the truer measure of what the film costs.
      draw_ms_average: work.length ? round(work.reduce((sum, ms) => sum + ms, 0) / work.length) : 0,
      draw_ms_p95: work.length ? round(work[Math.floor(work.length * 0.95)]) : 0,
      // Frames that took longer than one refresh at 30 a second.
      slow_frames: times.filter((ms) => ms > 34).length,
      draw_calls: info.render.calls,
      triangles: info.render.triangles,
      points: info.render.points,
      lines: info.render.lines,
      geometries: info.memory.geometries,
      textures: info.memory.textures,
      shader_programs: info.programs?.length || 0,
      actors: Math.max(this.built.actors, this.actors.size),
      build_ms: this.built.ms,
      canvas_width: size.x,
      canvas_height: size.y,
      pixel_ratio: this.renderer.getPixelRatio(),
      shadow_map: this.world.sun.shadow.mapSize.x,
      gpu: names ? String(gl.getParameter(names.UNMASKED_RENDERER_WEBGL)).slice(0, 120) : '',
      js_heap_bytes: heap ? heap.usedJSHeapSize : null,
      js_heap_limit_bytes: heap ? heap.jsHeapSizeLimit : null,
      hidden: document.hidden,
    };
  }

  /**
   * Small pictures of the film at the given times, handed to `onStill` one by one: for
   * looking at many shots side by side.
   */
  async stills(times, { width = 400, height = 225, onStill = () => {} } = {}) {
    if (!this.film || this.measuring) return;
    this.pause();
    this.measuring = true;
    const keep = this.time;
    const sheet = document.createElement('canvas');
    sheet.width = width;
    sheet.height = height;
    const pen = sheet.getContext('2d', { alpha: false });
    try {
      this.renderer.setPixelRatio(1);
      this.renderer.setSize(width, height, false);
      this.camera.aspect = width / height;
      this.camera.updateProjectionMatrix();
      for (let index = 0; index < times.length; index += 1) {
        this.time = Math.min(this.duration - 0.0001, times[index]);
        this.draw();
        pen.drawImage(this.canvas, 0, 0, width, height);
        onStill(index, sheet.toDataURL('image/jpeg', 0.82));
        if (index % 6 === 5) await breathe();
      }
    } finally {
      this.measuring = false;
      this.resize();
      this.seek(keep);
    }
  }

  /** Draws the shot's line of text onto a frame, where the page shows it. */
  caption(pen, width, height) {
    const text = this.film.shots[this.shotAt(this.time)]?.caption || '';
    if (!text) return;
    const size = Math.round(width * 0.0285);
    pen.font = `600 ${size}px ${getComputedStyle(document.documentElement).getPropertyValue('--display') || 'sans-serif'}`;
    const lines = [''];
    for (const word of text.split(/\s+/)) {
      const tried = lines[lines.length - 1] ? `${lines[lines.length - 1]} ${word}` : word;
      if (pen.measureText(tried).width > width * 0.84 && lines[lines.length - 1]) lines.push(word); else lines[lines.length - 1] = tried;
    }
    const wide = Math.max(...lines.map((line) => pen.measureText(line).width)) + size * 1.5;
    const tall = lines.length * size * 1.25 + size * 0.6;
    const top = height * 0.955 - tall;
    pen.fillStyle = '#231d12';
    pen.beginPath();
    pen.roundRect((width - wide) / 2, top, wide, tall, size * 0.3);
    pen.fill();
    pen.fillStyle = '#fffbf0';
    pen.textAlign = 'center';
    pen.textBaseline = 'middle';
    lines.forEach((line, row) => pen.fillText(line, width / 2, top + size * 0.3 + size * 1.25 * (row + 0.5)));
  }

  /**
   * Draws every frame of the film at `width` x `height` and runs it through a video
   * encoder, keeping nothing but the count of bytes: how large the film would be as a
   * video file, measured rather than guessed. A few frames are also sized as stills.
   */
  async measureRender({ width = 1920, height = 1080, fps = 30, onProgress = () => {} } = {}) {
    if (!this.film || this.measuring) return null;
    this.pause();
    this.measuring = true;
    const keep = this.time;
    const frames = Math.max(1, Math.round(this.duration * fps));
    const result = { width, height, fps, frames, seconds: this.duration, stills: null, video: null, error: '' };
    const sheet = document.createElement('canvas');
    sheet.width = width;
    sheet.height = height;
    const pen = sheet.getContext('2d', { alpha: false });
    const paintFrame = (index) => {
      this.time = Math.min(this.duration - 0.0001, index / fps);
      this.draw();
      pen.drawImage(this.canvas, 0, 0, width, height);
      const dark = this.darkness(this.time);
      if (dark > 0) { pen.fillStyle = `rgba(0,0,0,${dark})`; pen.fillRect(0, 0, width, height); }
      this.caption(pen, width, height);
    };
    try {
      this.renderer.setPixelRatio(1);
      this.renderer.setSize(width, height, false);
      this.camera.aspect = width / height;
      this.camera.updateProjectionMatrix();

      const samples = 6;
      const stills = { png: 0, jpeg: 0, webp: 0 };
      for (let sample = 0; sample < samples; sample += 1) {
        paintFrame(Math.floor(((sample + 0.5) * frames) / samples));
        for (const kind of Object.keys(stills)) stills[kind] += dataBytes(sheet.toDataURL(`image/${kind}`, 0.9));
      }
      result.stills = { samples, png_frame_bytes: Math.round(stills.png / samples), jpeg_frame_bytes: Math.round(stills.jpeg / samples), webp_frame_bytes: Math.round(stills.webp / samples), png_sequence_bytes: Math.round((stills.png / samples) * frames), jpeg_sequence_bytes: Math.round((stills.jpeg / samples) * frames) };
      await breathe();

      const chosen = await pickEncoder(width, height, fps);
      if (chosen) {
        let [bytes, chunks, keys, failed] = [0, 0, 0, null];
        const encoder = new VideoEncoder({ output: (chunk) => { bytes += chunk.byteLength; chunks += 1; if (chunk.type === 'key') keys += 1; }, error: (error) => { failed = error; } });
        encoder.configure(chosen.config);
        const started = performance.now();
        for (let index = 0; index < frames && !failed; index += 1) {
          paintFrame(index);
          const frame = new VideoFrame(sheet, { timestamp: Math.round((index * 1e6) / fps), duration: Math.round(1e6 / fps) });
          encoder.encode(frame, { keyFrame: index % (fps * 2) === 0, ...chosen.frame });
          frame.close();
          if (encoder.encodeQueueSize > 6) await new Promise((resolve) => { encoder.addEventListener('dequeue', resolve, { once: true }); setTimeout(resolve, 2000); });
          if (index % 30 === 0) { onProgress(index / frames); await breathe(); }
        }
        if (!failed) await encoder.flush();
        if (encoder.state !== 'closed') encoder.close();
        if (failed) throw failed;
        const seconds = (performance.now() - started) / 1000;
        result.video = { codec: chosen.label, codec_string: chosen.codec, mode: chosen.mode, quantizer: chosen.quantizer, target_bits_per_second: chosen.bitrate, bytes, chunks, key_frames: keys, bits_per_second: Math.round((bytes * 8) / this.duration), encode_seconds: Math.round(seconds * 10) / 10, speed: Math.round((this.duration / seconds) * 10) / 10 };
      }
    } catch (error) {
      result.error = String(error?.message || error).slice(0, 200);
    } finally {
      this.measuring = false;
      this.resize();
      this.seek(keep);
    }
    return result;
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
// `parts` are the buttons of the bar under the screen: chapters in a long film, shots
// otherwise. `partStarts` is when each begins.
const live = { caption: null, chapter: null, time: null, fill: null, toggle: null, parts: [], partStarts: [], part: -1, rows: [] };

function onTime(time, playing) {
  const film = filmOf();
  if (!film || !player) return;
  const index = player.shotAt(time);
  const caption = film.shots[index]?.caption || '';
  if (live.caption && live.caption.textContent !== caption) {
    live.caption.textContent = caption;
    live.caption.hidden = !caption;
    // A new line rises into place; the class is dropped on the next frame so the move is seen.
    live.caption.classList.add('is-new');
    void live.caption.offsetWidth;
    live.caption.classList.remove('is-new');
  }
  if (live.time) live.time.textContent = t('film.time', { now: clock(time), total: clock(player.duration) });
  if (live.fill) live.fill.style.setProperty('width', `${player.duration ? (time / player.duration) * 100 : 0}%`);
  if (live.toggle && live.toggle.dataset.playing !== String(playing)) {
    live.toggle.dataset.playing = String(playing);
    live.toggle.replaceChildren(icon(playing ? 'pause' : 'play', 22));
    live.toggle.setAttribute('aria-label', t(playing ? 'film.pause' : 'film.play'));
    live.toggle.setAttribute('title', t(playing ? 'film.pause' : 'film.play'));
  }
  const mark = (element, current) => { if (current) element.setAttribute('aria-current', 'true'); else element.removeAttribute('aria-current'); };
  let part = 0;
  while (part < live.partStarts.length - 1 && time >= live.partStarts[part + 1]) part += 1;
  live.parts.forEach((element, at) => mark(element, at === part));
  // In a long film the bar is wider than its track: keep the part that is playing in view.
  if (part !== live.part) {
    live.part = part;
    const [now, track] = [live.parts[part], live.parts[part]?.closest('.film-track')];
    if (track && track.scrollWidth > track.clientWidth) track.scrollLeft = now.offsetLeft - (track.clientWidth - now.offsetWidth) / 2;
  }
  live.rows.forEach((element, at) => mark(element, at === index));
  // A chapter announces itself for a moment when it starts.
  const chapter = player.chapterAt(time);
  if (live.chapter) {
    const announce = !!chapter && time - chapter.start < CHAPTER_TITLE_SECONDS;
    if (announce) live.chapter.replaceChildren(h('span', { class: 'film-chapter-number', text: String(chapter.index + 1) }), h('span', { text: chapter.title }));
    live.chapter.classList.toggle('is-on', announce);
  }
}

/** Playback stopped: what it took goes to the telemetry log, if there was enough of it to say anything. */
function onStop(stats) {
  const asset = state.film.asset;
  if (!asset || stats.frames < 30) return;
  state.film.played = stats;
  api.post('/telemetry', { kind: 'film.play', asset_id: asset.id, data: stats }).catch(() => {});
  emit('film-panel');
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
  live.chapter = h('p', { class: 'film-chapter' });
  screen = h('div', { class: 'film-screen' }, live.chapter, live.caption);
  try { player = new FilmPlayer(screen, { onTime, onStop }); } catch (error) { console.error(error); player = null; }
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
  const starts = [];
  let total = 0;
  for (const shot of film?.shots || []) { starts.push(total); total += shot.seconds; }
  // A long film is stepped through by chapter: two hundred shot buttons help nobody.
  const chapters = film?.chapters || [];
  const parts = chapters.length
    ? chapters.map((chapter, index) => ({ from: starts[chapter.shot], to: index + 1 < chapters.length ? starts[chapters[index + 1].shot] : total, key: 'film.chapter_label', text: chapter.title }))
    : (film?.shots || []).map((shot, index) => ({ from: starts[index], to: starts[index] + shot.seconds, key: 'film.shot_label', text: shot.caption }));
  live.partStarts = parts.map((part) => part.from);
  live.part = -1;
  live.parts = parts.map((part, index) => {
    const label = t(part.key, { n: index + 1, from: clock(part.from), to: clock(part.to), caption: part.text });
    return h('button', { class: 'film-shot', type: 'button', style: { 'flex-grow': String(part.to - part.from) }, 'aria-label': label, title: label, onClick: () => run('film.seek', part.from) }, String(index + 1));
  });
  add(root,
    h('div', { class: 'film-stage' }, screen),
    h('div', { class: 'film-bar', role: 'group', 'aria-label': t('film.controls') },
      live.toggle,
      h('button', { class: 'btn btn-light btn-icon', type: 'button', disabled: !film, 'aria-label': t('film.restart'), title: t('film.restart'), onClick: () => run('film.seek', 0) }, icon('restart', 20)),
      live.time,
      // The parts and the line under them scroll together when there are more parts than fit.
      h('div', { class: 'film-track' }, h('div', { class: 'film-rail' }, h('div', { class: 'film-shots' }, live.parts), h('span', { class: 'film-progress', 'aria-hidden': 'true' }, live.fill)))));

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
  const [minutesId, notesId] = [uid('minutes'), uid('notes')];
  const minutes = h('input', { id: minutesId, type: 'number', min: 2, max: 30, step: 1, value: String(draft.minutes), inputmode: 'numeric', onInput: () => { draft.minutes = Math.max(2, Math.min(30, Math.round(Number(minutes.value) || 2))); } });
  const notes = h('textarea', { id: notesId, rows: 6, maxlength: 16000, value: draft.notes, placeholder: t('film.notes_placeholder'), onInput: () => { draft.notes = notes.value; } });
  const long = h('details', { class: 'fold', open: state.folds.has('film.long') || draft.longBusy },
    h('summary', { class: 'fold-head' }, h('span', { text: t('film.long') }), icon('chevron', 18)),
    h('div', { class: 'fold-body' },
      h('p', { class: 'hint', text: t('film.long_hint') }),
      h('div', { class: 'field' }, h('label', { for: minutesId, text: t('film.minutes') }), minutes),
      h('div', { class: 'field' }, h('label', { for: notesId, text: t('film.notes') }), notes, h('p', { class: 'hint', text: t('film.notes_hint') })),
      ready
        ? h('button', { class: 'btn btn-primary btn-wide', type: 'button', disabled: draft.longBusy, onClick: () => { if (!needIdea()) run('film.long'); } }, icon('play_animation', 18), h('span', { text: t(draft.longBusy ? 'film.writing' : 'film.long_write', { model: llm.status.model || t('llm.no_model') }) }))
        : h('p', { class: 'hint', text: t('film.no_model') }),
      h('p', { class: 'llm-note', id: 'film-long-status', role: 'status', 'aria-busy': String(draft.longBusy) }, draft.longNote ? h('span', { text: draft.longNote }) : null)));
  long.addEventListener('toggle', () => { if (long.open) state.folds.add('film.long'); else state.folds.delete('film.long'); });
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
    long,
    manual);
}

function script() {
  const asset = state.film.asset;
  const film = filmOf();
  if (!film) return null;
  let start = 0;
  live.rows = [];
  const opens = new Map((film.chapters || []).map((chapter, index) => [chapter.shot, [index + 1, chapter.title]]));
  const rows = film.shots.flatMap((shot, index) => {
    const from = start;
    start += shot.seconds;
    const row = h('button', { class: 'script-shot', type: 'button', onClick: () => run('film.seek', from) },
      h('span', { class: 'script-time', text: clock(from) }),
      h('span', { class: 'script-text' }, h('strong', { text: shot.caption || t('film.no_caption') }), shot.picture ? h('span', { class: 'muted', text: shot.picture }) : null));
    live.rows.push(row);
    const chapter = opens.get(index);
    return [chapter ? h('li', { class: 'script-chapter' }, h('span', { class: 'script-chapter-number', text: String(chapter[0]) }), h('span', { text: chapter[1] })) : null, h('li', {}, row)];
  });
  const cast = film.cast.map((member) => state.catalog.find((view) => view.asset.id === member.asset_id)?.asset).filter(Boolean);
  return [
    h('section', { class: 'film-script', 'aria-labelledby': 'film-script-title' },
      h('h3', { class: 'section-title', id: 'film-script-title', text: t('film.script') }),
      h('p', { class: 'script-title', text: asset.name }),
      film.logline ? h('p', { class: 'script-logline', text: film.logline }) : null,
      h('p', { class: 'hint', text: t(film.chapters?.length ? 'film.script_meta_long' : 'film.script_meta', { seconds: Math.round(start), length: clock(start), chapters: film.chapters?.length || 0, shots: film.shots.length, author: asset.author }) }),
      h('ol', { class: 'script-shots' }, rows)),
    h('section', { 'aria-labelledby': 'film-cast-title' },
      h('h3', { class: 'section-title', id: 'film-cast-title', text: t('film.cast') }),
      h('ul', { class: 'cast-list' }, cast.map((member) => h('li', {}, h('button', { class: 'cast-member', type: 'button', title: t('library.open_asset', { name: member.name }), onClick: () => run('asset.open', member.id).then(() => run('mode.set', 'assets')) },
        h('span', { class: 'cast-art' }, assetArt(member)), h('span', { class: 'cast-name', text: member.name }))))),
      h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('film.delete') }, icon('trash', 18), h('span', { text: t('film.delete') }))),
  ];
}

/** The review of the open film, once it has been fetched. */
const reviewOf = () => (state.film.review?.asset === state.film.asset?.id ? state.film.review : null);
const REVIEW_CODES = ['no_subject', 'still', 'repeat', 'fragment'];

/** How the film reads to a viewer, and what can be done about what the review found. */
function quality() {
  const asset = state.film.asset;
  if (!asset?.film) return null;
  const draft = state.film;
  const seen = reviewOf();
  const fragments = seen?.counts.fragment || 0;
  return h('section', { class: 'film-quality', 'aria-labelledby': 'film-quality-title' },
    h('h3', { class: 'section-title', id: 'film-quality-title', text: t('review.title') }),
    seen
      ? [h('p', { text: t(seen.flagged ? 'review.summary' : 'review.clean', { flagged: seen.flagged, shots: seen.shots, percent: Math.round((seen.flagged * 100) / Math.max(1, seen.shots)) }) }),
        seen.flagged ? facts(REVIEW_CODES.filter((code) => seen.counts[code]).map((code) => [t(`review.count_${code}`), String(seen.counts[code])])) : null]
      : h('p', { class: 'hint', text: t('review.loading') }),
    h('div', { class: 'film-quality-actions' },
      h('button', { class: 'btn btn-secondary', type: 'button', disabled: !player || draft.reviewBusy, onClick: () => run('film.board') }, icon('library', 18), h('span', { text: t('review.board') })),
      fragments ? h('button', { class: 'btn btn-secondary', type: 'button', disabled: draft.reviewBusy, onClick: () => run('film.mend') }, icon('check', 18), h('span', { text: t('review.mend', { n: fragments }) })) : null),
    h('p', { class: 'llm-note', id: 'film-review-status', role: 'status', 'aria-busy': String(!!draft.reviewBusy) }, draft.reviewNote ? h('span', { text: draft.reviewNote }) : null));
}

/**
 * The storyboard: every shot of the film as a small picture with its caption and what
 * the review found in it, chapter by chapter. A chapter whose pictures do not fit can
 * be staged again from here.
 */
function openBoard() {
  const film = filmOf();
  if (!film || !player) return;
  const seen = reviewOf();
  const found = new Map();
  for (const finding of seen?.findings || []) found.set(finding.shot, [...(found.get(finding.shot) || []), finding.code]);
  const starts = [];
  let total = 0;
  for (const shot of film.shots) { starts.push(total); total += shot.seconds; }
  const chapters = film.chapters?.length ? film.chapters : [{ title: state.film.asset.name, shot: 0 }];
  const ready = !!state.llm.status?.ready;
  const dialog = h('dialog', { class: 'dialog board', 'aria-labelledby': 'board-title' });
  const pictures = [];
  const card = (shot, index) => {
    const picture = h('img', { alt: '', width: 400, height: 225 });
    pictures.push(picture);
    return h('li', {}, h('button', { class: 'board-card', type: 'button', onClick: () => { dialog.close(); run('film.seek', starts[index]); } },
      h('span', { class: 'board-picture' }, picture),
      h('span', { class: 'board-time', text: t('review.shot_at', { n: index + 1, time: clock(starts[index]), seconds: shot.seconds }) }),
      h('strong', { text: shot.caption || t('film.no_caption') }),
      shot.picture ? h('span', { class: 'muted', text: shot.picture }) : null,
      (found.get(index) || []).length ? h('span', { class: 'board-flags' }, found.get(index).map((code) => h('span', { class: 'board-flag', text: t(`review.${code}`) }))) : null));
  };
  const parts = chapters.map((chapter, at) => {
    const end = at + 1 < chapters.length ? chapters[at + 1].shot : film.shots.length;
    const flagged = seen?.chapters[at]?.flagged ?? 0;
    return h('section', { class: 'board-chapter' },
      h('div', { class: 'board-chapter-head' },
        h('h3', {}, chapters.length > 1 ? h('span', { class: 'script-chapter-number', text: String(at + 1) }) : null, h('span', { text: chapter.title })),
        h('span', { class: 'muted', text: t(flagged ? 'review.chapter_flagged' : 'review.chapter_clean', { flagged, shots: end - chapter.shot }) }),
        ready ? h('button', { class: 'btn btn-secondary', type: 'button', disabled: state.film.reviewBusy, onClick: () => { dialog.close(); run('film.restage', at + 1); } }, icon('generate', 18), h('span', { text: t('review.restage') })) : null),
      h('ol', { class: 'board-grid', start: chapter.shot + 1 }, film.shots.slice(chapter.shot, end).map((shot, offset) => card(shot, chapter.shot + offset))));
  });
  dialog.append(
    h('div', { class: 'dialog-head' },
      h('h2', { id: 'board-title', text: t('review.board_title', { name: state.film.asset.name, shots: film.shots.length }) }),
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('common.close'), onClick: () => dialog.close() }, icon('x'))),
    h('div', { class: 'dialog-body' }, h('p', { class: 'hint', text: t('review.board_hint') }), parts));
  dialog.addEventListener('close', () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  // Each picture is taken a little past the middle of its shot, when what enters has arrived.
  player.stills(film.shots.map((shot, index) => starts[index] + shot.seconds * 0.7), { onStill: (index, url) => { pictures[index].src = url; } });
}

const number = (value, digits = 0) => new Intl.NumberFormat(document.documentElement.lang || 'id', { maximumFractionDigits: digits }).format(value);
function bytes(value) {
  if (value == null) return '–';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let [amount, unit] = [value, 0];
  while (amount >= 1024 && unit < units.length - 1) { amount /= 1024; unit += 1; }
  return `${number(amount, unit ? 1 : 0)} ${units[unit]}`;
}
const seconds = (ms) => t('telemetry.seconds', { n: number(ms / 1000, 1) });
/** What a call to the model was for, in the page's language: the plan, the cast, chapter 3. */
function stageName(stage) {
  if (!stage || stage === 'script') return '';
  const chapter = /^chapter (\d+)$/.exec(stage);
  return `${chapter ? t('telemetry.stage_chapter', { n: chapter[1] }) : t(`telemetry.stage_${stage}`)}: `;
}
const facts = (rows) => h('dl', { class: 'facts' }, rows.filter(Boolean).flatMap(([label, value]) => [h('dt', { text: label }), h('dd', { text: String(value) })]));

/** What the open film cost to write, to store and to play, and how large it would be as a video file. */
function telemetry() {
  const asset = state.film.asset;
  if (!asset?.film) return null;
  const draft = state.film;
  const seen = draft.telemetry?.asset === asset.id ? draft.telemetry : null;
  const last = (kind) => [...(seen?.events || [])].reverse().find((event) => event.kind === kind);
  const [made, played, measured] = [last('film.create'), draft.played || last('film.play'), last('film.render_measure')];
  const group = (title, ...body) => h('div', { class: 'telemetry-group' }, h('h4', { text: t(title) }), body);
  const row = (key, value) => [t(key), value];

  const usage = made?.usage;
  const writing = made
    ? [facts([
      row('telemetry.model', made.model),
      row(made.long ? 'telemetry.calls' : 'telemetry.attempts', number(made.attempts)),
      row('telemetry.tokens_in', number(usage.prompt_tokens)),
      row('telemetry.tokens_out', number(usage.completion_tokens)),
      usage.reasoning_tokens ? row('telemetry.tokens_reasoning', number(usage.reasoning_tokens)) : null,
      usage.cached_tokens ? row('telemetry.tokens_cached', number(usage.cached_tokens)) : null,
      row('telemetry.tokens_total', number(usage.total_tokens)),
      row('telemetry.model_time', seconds(made.model_ms)),
      row('telemetry.speed', t('telemetry.tokens_per_second', { n: number(made.tokens_per_second, 1) })),
    ]),
    usage.estimated ? h('p', { class: 'hint', text: t('telemetry.estimated') }) : null,
    made.calls.length > 1 ? h('ol', { class: 'telemetry-calls' }, made.calls.map((call) => h('li', { text: `${stageName(call.stage)}${t(`telemetry.call_${call.outcome}`, { tokens: number(call.usage.total_tokens), time: seconds(call.millis), issues: [...new Set(call.issues)].slice(0, 4).join(', ') })}` }))) : null]
    : [h('p', { class: 'hint', text: t('telemetry.no_writing') })];

  const film = seen?.film;
  const content = film ? facts([
    row('telemetry.duration', seconds(film.seconds * 1000)),
    seen.chapters ? row('telemetry.chapters', number(seen.chapters)) : null,
    row('telemetry.shots', number(film.shots)),
    row('telemetry.cues', t('telemetry.cues_moving', { n: number(film.cues), moving: number(film.moving_cues) })),
    row('telemetry.cast', number(film.cast)),
    row('telemetry.most_performers', number(film.most_performers)),
    row('telemetry.scenery', t('telemetry.scenery_effects', { scenery: number(film.scenery), effects: number(film.effects) })),
    row('telemetry.stored', bytes(seen.manifest_bytes)),
  ]) : null;

  const playback = played ? facts([
    row('telemetry.fps', number(played.fps, 1)),
    row('telemetry.frame_time', t('telemetry.frame_ms', { average: number(played.frame_ms_average, 1), p95: number(played.frame_ms_p95, 1), max: number(played.frame_ms_max, 1) })),
    played.draw_ms_average != null ? row('telemetry.draw_work', t('telemetry.draw_ms', { average: number(played.draw_ms_average, 1), p95: number(played.draw_ms_p95, 1) })) : null,
    row('telemetry.slow_frames', t('telemetry.of', { n: number(played.slow_frames), total: number(played.frames) })),
    row('telemetry.draw_calls', number(played.draw_calls)),
    row('telemetry.triangles', number(played.triangles)),
    row('telemetry.performers_built', t('telemetry.built_in', { n: number(played.actors), ms: number(played.build_ms) })),
    row('telemetry.canvas', `${played.canvas_width} × ${played.canvas_height}`),
    played.js_heap_bytes ? row('telemetry.js_memory', bytes(played.js_heap_bytes)) : null,
    played.gpu ? row('telemetry.gpu', played.gpu) : null,
  ]) : h('p', { class: 'hint', text: t('telemetry.no_playback') });

  const used = seen?.resources;
  const server = used ? facts([
    row('telemetry.memory', t('telemetry.memory_peak', { now: bytes(used.process.rss_bytes), peak: bytes(used.process.peak_rss_bytes) })),
    row('telemetry.cpu', seconds(used.process.cpu_user_ms + used.process.cpu_system_ms)),
    row('telemetry.machine', t('telemetry.cores_memory', { cores: number(used.system.cores), memory: bytes(used.system.memory_bytes) })),
    row('telemetry.disk', t('telemetry.files', { size: bytes(used.storage.bytes), n: number(used.storage.files) })),
    row('telemetry.log', seen.path),
  ]) : null;

  const video = measured?.video;
  const render = [
    seen?.render ? facts(seen.render.map((format) => [format.name, t('telemetry.render_row', { frames: number(format.frames), low: bytes(format.low_bytes), high: bytes(format.high_bytes), raw: bytes(format.raw_bytes) })])) : null,
    h('p', { class: 'hint', text: t('telemetry.render_hint') }),
    measured ? facts([
      video ? row('telemetry.measured', t('telemetry.measured_value', { size: bytes(video.bytes), codec: video.codec, format: `${measured.width}×${measured.height}, ${measured.fps} fps`, rate: number(video.bits_per_second / 1e6, 2) })) : row('telemetry.measured', t('telemetry.no_encoder')),
      video ? row('telemetry.measured_how', t(video.mode === 'quantizer' ? 'telemetry.mode_quality' : 'telemetry.mode_bitrate', { q: video.quantizer, rate: number((video.target_bits_per_second || 0) / 1e6, 0), time: seconds(video.encode_seconds * 1000), speed: number(video.speed, 1) })) : null,
      measured.stills ? row('telemetry.stills', t('telemetry.stills_value', { png: bytes(measured.stills.png_frame_bytes), jpeg: bytes(measured.stills.jpeg_frame_bytes), sequence: bytes(measured.stills.png_sequence_bytes) })) : null,
      measured.error ? row('telemetry.measure_error', measured.error) : null,
    ]) : null,
    h('button', { class: 'btn btn-secondary', type: 'button', disabled: draft.measuring, onClick: () => run('film.measure') }, icon('validate', 18), h('span', { text: t(draft.measuring ? 'telemetry.measuring' : 'telemetry.measure') })),
    h('p', { class: 'llm-note', role: 'status', 'aria-busy': String(draft.measuring) }, draft.measureNote ? h('span', { text: draft.measureNote }) : null),
  ];

  const fold = h('details', { class: 'fold', open: state.folds.has('film.telemetry') },
    h('summary', { class: 'fold-head' }, h('span', { text: t('telemetry.title') }), icon('chevron', 18)),
    h('div', { class: 'fold-body telemetry' },
      group('telemetry.writing', writing),
      content ? group('telemetry.content', content) : null,
      group('telemetry.playback', playback),
      group('telemetry.render', render),
      server ? group('telemetry.server', server) : null));
  fold.addEventListener('toggle', () => { if (fold.open) state.folds.add('film.telemetry'); else state.folds.delete('film.telemetry'); });
  return fold;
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
    quality(),
    telemetry(),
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
    Object.assign(state.film, { asset: saved.asset, issues: [], played: null, measureNote: '', reviewNote: '' });
    emit('film');
    run('film.telemetry');
    run('film.review');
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
      Object.assign(state.film, { asset: found, played: null, measureNote: '', reviewNote: '' });
      if (state.mode !== 'film') await run('mode.set', 'film'); else emit('film');
      run('film.telemetry');
      run('film.review');
    }),
    // How the open film reads to a viewer.
    'film.review': async () => {
      const asset = state.film.asset;
      if (!asset) return;
      try {
        const seen = await api.get(`/films/${asset.id}/review`);
        if (state.film.asset?.id !== asset.id) return;
        state.film.review = { ...seen, asset: asset.id };
        emit('film-panel');
      } catch { /* the page works without its review */ }
    },
    'film.board': () => openBoard(),
    // Puts sentences back together that were cut across shots; no word changes.
    'film.mend': () => guarded(async () => {
      const asset = state.film.asset;
      if (!asset) return;
      const mended = await api.post(`/films/${asset.id}/mend`, {});
      await refreshLibrary();
      Object.assign(state.film, { asset: mended.asset, reviewNote: t(mended.mended ? 'review.mended' : 'review.mend_none', { n: mended.mended }) });
      emit('film');
      run('film.review');
    }),
    // New pictures for one chapter, with its words left exactly as they are.
    'film.restage': async (chapter) => {
      const draft = state.film;
      const asset = draft.asset;
      const model = state.llm.status?.model;
      if (!asset || draft.reviewBusy || !model) return;
      const before = reviewOf()?.chapters[chapter - 1]?.flagged ?? 0;
      Object.assign(draft, { reviewBusy: true, reviewNote: t('review.restaging', { n: chapter, model, time: clock(0) }) });
      emit('film-panel');
      try {
        const { job } = await api.post(`/llm/films/${asset.id}/chapters/${chapter}/restage`, {});
        for (;;) {
          await new Promise((resolve) => { setTimeout(resolve, 2500); });
          const seen = await api.get(`/jobs/${job}`);
          if (seen.finished) {
            if (!seen.result) { failed(seen.error, model); [draft.reviewNote, draft.note] = [draft.note, '']; break; }
            await refreshLibrary();
            draft.asset = seen.result.asset;
            draft.reviewBusy = false;
            emit('film');
            await run('film.review');
            draft.reviewNote = t('review.restaged', { n: chapter, before, after: reviewOf()?.chapters[chapter - 1]?.flagged ?? 0, tokens: number(seen.result.usage.total_tokens), time: clock(seen.elapsed_ms / 1000) });
            sound('save');
            break;
          }
          draft.reviewNote = t('review.restaging', { n: chapter, model, time: clock(seen.elapsed_ms / 1000) });
          const status = $('#film-review-status');
          if (status) status.replaceChildren(h('span', { text: draft.reviewNote }));
        }
      } catch (error) {
        failed(error, model);
        [draft.reviewNote, draft.note] = [draft.note, ''];
      }
      draft.reviewBusy = false;
      emit('film-panel');
    },
    // What the log holds about the open film, with what the server is using right now.
    'film.telemetry': async () => {
      const asset = state.film.asset;
      if (!asset) return;
      try {
        const seen = await api.get('/telemetry', { asset: asset.id, kind: 'film.', limit: 80 });
        if (state.film.asset?.id !== asset.id) return;
        state.film.telemetry = { ...seen, asset: asset.id };
        emit('film-panel');
      } catch { /* the page works without its telemetry */ }
    },
    'film.measure': async () => {
      const draft = state.film;
      const asset = draft.asset;
      if (!asset || !player || draft.measuring) return;
      Object.assign(draft, { measuring: true, measureNote: t('telemetry.measure_start') });
      state.folds.add('film.telemetry');
      emit('film-panel');
      const measured = await player.measureRender({ onProgress: (done) => { const note = $('#panel .telemetry [role="status"] span'); if (note) note.textContent = t('telemetry.measure_progress', { percent: Math.round(done * 100) }); } });
      draft.measuring = false;
      draft.measureNote = !measured ? '' : measured.error ? t('telemetry.measure_failed', { reason: measured.error }) : t('telemetry.measure_done');
      if (measured) await api.post('/telemetry', { kind: 'film.render_measure', asset_id: asset.id, data: measured }).catch(() => {});
      emit('film-panel');
      run('film.telemetry');
    },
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
    // A long film is written in the background; the page asks how it is going.
    'film.long': async () => {
      const draft = state.film;
      const model = state.llm.status?.model;
      if (draft.longBusy) return;
      if (!model) { draft.longNote = t('llm.choose_model'); run('recipe.open', ''); return; }
      Object.assign(draft, { longBusy: true, issues: [], note: '', longNote: t('film.long_start', { model }) });
      state.folds.add('film.long');
      emit('film-panel');
      try {
        const { job } = await api.post('/llm/films/long', { idea: draft.idea, seconds: draft.minutes * 60, notes: draft.notes });
        for (;;) {
          await new Promise((resolve) => { setTimeout(resolve, 2500); });
          const seen = await api.get(`/jobs/${job}`);
          if (seen.finished) {
            if (seen.result) {
              draft.longNote = t('film.long_done', { model: seen.result.model, name: seen.result.asset.name, tokens: number(seen.result.usage.total_tokens), time: clock(seen.elapsed_ms / 1000) });
              draft.longBusy = false;
              sound('save');
              await adopt(seen.result);
            } else {
              failed(seen.error, model);
              [draft.longNote, draft.note] = [draft.note, ''];
            }
            break;
          }
          draft.longNote = t(`film.long_stage_${seen.stage}`, { done: seen.done, total: seen.total, tokens: number(seen.tokens), time: clock(seen.elapsed_ms / 1000) });
          const status = $('#film-long-status');
          if (status) status.replaceChildren(h('span', { text: draft.longNote }));
        }
      } catch (error) {
        failed(error, model);
        [draft.longNote, draft.note] = [draft.note, ''];
      }
      draft.longBusy = false;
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
