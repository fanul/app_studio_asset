// The 3D stage: one WebGL view of the figure on its pedestal, an orbiting camera with
// named views, and a second small renderer that draws thumbnails and reference views.
// Nothing here knows about panels or the API; it is handed a look and a style.

import * as THREE from '../vendor/three/three.module.js';
import { buildFigure, buildModel, poseOf, mixPose, movePose } from './figure.js';

const DEG = Math.PI / 180;
const FOV = 26;
const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/** Camera presets: azimuth and elevation in degrees. `face` also moves closer. */
export const ANGLES = { front: [0, 6], three_quarter: [35, 10], side: [90, 6], back: [180, 6], top: [0, 66], bottom: [0, -66], face: [0, 4] };

const BODY = { target: [0, 0.94, 0], distance: 7.1 };
const FACE = { target: [0, 1.62, 0], distance: 3.4 };

export function addLights(scene) {
  scene.add(new THREE.HemisphereLight(0xffffff, 0xd8cbb4, 2.0));
  const key = new THREE.DirectionalLight(0xffffff, 2.1);
  key.position.set(2.6, 4.6, 4.2);
  scene.add(key);
  const fill = new THREE.DirectionalLight(0xffffff, 0.55);
  fill.position.set(-3.2, 2, -2.4);
  scene.add(fill);
}

export function place(camera, [x, y, z], distance, azimuth, elevation) {
  const az = azimuth * DEG;
  const el = elevation * DEG;
  camera.position.set(x + distance * Math.sin(az) * Math.cos(el), y + distance * Math.sin(el), z + distance * Math.cos(az) * Math.cos(el));
  camera.lookAt(x, y, z);
}

/** Where to look and from how far so that a model of these bounds fills `fill` of the view. */
function frameOf(bounds, aspect, fill) {
  const size = bounds.getSize(new THREE.Vector3());
  const centre = bounds.getCenter(new THREE.Vector3());
  const reach = Math.max(size.y, Math.max(size.x, size.z) / Math.max(0.5, aspect));
  return { target: [0, centre.y, 0], distance: Math.max(2, reach / (2 * Math.tan((FOV * DEG) / 2)) / fill) };
}

export class Stage3D {
  /** `host` is the element the canvas fills. Throws when WebGL is not available. */
  constructor(host, { onAngle } = {}) {
    this.host = host;
    this.onAngle = onAngle || (() => {});
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    this.renderer.setClearColor(0x000000, 0);
    this.canvas = this.renderer.domElement;
    this.canvas.className = 'stage3d';
    host.append(this.canvas);

    this.scene = new THREE.Scene();
    addLights(this.scene);
    this.camera = new THREE.PerspectiveCamera(FOV, 1, 0.1, 60);
    this.pedestalMaterial = new THREE.MeshStandardMaterial({ color: '#EBCF7C', roughness: 1 });
    this.pedestal = new THREE.Mesh(new THREE.CylinderGeometry(1.02, 1.09, 0.14, 72), this.pedestalMaterial);
    this.pedestal.position.y = -0.07;
    this.pedestal.renderOrder = -2;
    this.scene.add(this.pedestal);
    this.shadows = new THREE.Group();
    this.scene.add(this.shadows);
    this.shadowMaterial = new THREE.MeshBasicMaterial({ color: 0x3a2c14, transparent: true, opacity: 0.16, depthWrite: false });

    this.style = { shape: '3d', material: 'cloth', outline: 'sticker', quality: 'auto' };
    this.figures = [];
    this.look = null;
    this.model = null;
    this.held = [];
    this.kind = 'figure';
    this.base = BODY;
    this.poseId = null;
    this.builtKey = '';
    this.view = { azimuth: 0, elevation: 6, distance: BODY.distance, target: [...BODY.target] };
    this.goal = null;
    this.pose = poseOf('idle');
    this.poseFrom = null;
    this.poseTo = this.pose;
    this.poseT = 1;
    this.playing = !reducedMotion();
    this.started = performance.now();
    this.frameRequested = false;
    this.last = 0;

    this.observer = new ResizeObserver(() => this.resize());
    this.observer.observe(host);
    this.bindPointer();
    this.resize();
  }

  bindPointer() {
    const canvas = this.canvas;
    let from = null;
    canvas.addEventListener('pointerdown', (event) => {
      if (event.button > 0) return;
      from = { x: event.clientX, y: event.clientY, azimuth: this.view.azimuth, elevation: this.view.elevation, moved: false };
      canvas.setPointerCapture(event.pointerId);
    });
    canvas.addEventListener('pointermove', (event) => {
      if (!from) return;
      const dx = event.clientX - from.x;
      const dy = event.clientY - from.y;
      if (!from.moved && Math.hypot(dx, dy) < 4) return;
      if (!from.moved) { from.moved = true; this.goal = null; this.onAngle(null); canvas.classList.add('is-dragging'); }
      this.view.azimuth = from.azimuth - dx * 0.45;
      this.view.elevation = Math.max(-80, Math.min(80, from.elevation + dy * 0.3));
      this.invalidate();
    });
    const end = () => { from = null; canvas.classList.remove('is-dragging'); };
    canvas.addEventListener('pointerup', end);
    canvas.addEventListener('pointercancel', end);
    canvas.addEventListener('wheel', (event) => {
      event.preventDefault();
      this.goal = null;
      this.view.distance = Math.max(1.6, Math.min(24, this.view.distance * Math.exp(event.deltaY * 0.0012)));
      this.invalidate();
    }, { passive: false });
  }

  /** Arrow keys orbit, plus and minus zoom; used when the canvas has focus. */
  nudge(dAzimuth, dElevation, zoom = 1) {
    this.goal = null;
    this.onAngle(null);
    this.view.azimuth += dAzimuth;
    this.view.elevation = Math.max(-80, Math.min(80, this.view.elevation + dElevation));
    this.view.distance = Math.max(1.6, Math.min(24, this.view.distance * zoom));
    this.invalidate();
  }

  resize() {
    const width = Math.max(1, this.host.clientWidth);
    const height = Math.max(1, this.host.clientHeight);
    const cap = { low: 1, auto: 2, high: 3 }[this.style.quality] || 2;
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, cap));
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
    this.invalidate();
  }

  setStage({ pedestal }) {
    this.pedestalMaterial.color.set(pedestal);
    this.invalidate();
  }

  setStyle(style) {
    const next = { ...this.style, ...style };
    const rebuild = ['shape', 'material', 'outline'].some((key) => next[key] !== this.style[key]);
    const requality = next.quality !== this.style.quality;
    const reshape = next.shape !== this.style.shape;
    this.style = next;
    if (rebuild) this.rebuild();
    if (requality) this.resize();
    if (reshape) this.setAngle(this.angle || 'front', true);
  }

  /**
   * Shows a subject: `{ look, held }` for a character (held = item models it carries),
   * `{ model }` for anything else, or null to clear the stage. A pose eases to its new value.
   */
  setSubject(subject, catalog) {
    this.catalog = catalog;
    const look = subject?.look || null;
    // The look object is edited in place, so what was shown is remembered by value.
    const shown = this.poseId;
    this.look = look;
    this.held = subject?.held || [];
    this.model = subject?.model || null;
    this.poseId = look ? look.pose : null;
    if (!look && !this.model) { this.clear(); this.builtKey = ''; this.invalidate(); return; }
    if (look && shown !== look.pose) {
      this.poseFrom = this.pose;
      this.poseTo = poseOf(look.pose);
      this.poseT = shown && !reducedMotion() ? 0 : 1;
    }
    const key = JSON.stringify(look ? [{ ...look, pose: '', motion: '' }, this.held] : this.model);
    if (key !== this.builtKey) {
      const kind = look ? 'figure' : 'model';
      const reframe = this.kind !== kind || kind === 'model';
      this.kind = kind;
      this.builtKey = key;
      this.rebuild();
      if (reframe) this.setAngle(this.angle || 'front', true);
    }
    this.invalidate();
  }

  clear() {
    for (const figure of this.figures) { this.scene.remove(figure.root); figure.dispose(); }
    this.figures = [];
    this.shadows.clear();
  }

  rebuild() {
    this.clear();
    const { shape, material, outline } = this.style;
    this.base = BODY;
    this.pedestal.scale.set(1, 1, 1);
    if (this.model) {
      const built = buildModel(this.model, { material, outline });
      const size = built.bounds.getSize(new THREE.Vector3());
      this.base = frameOf(built.bounds, this.camera.aspect, 0.5);
      this.scene.add(built.root);
      this.figures = [built];
      this.pedestal.scale.set(Math.max(1, size.x / 1.7), 1, Math.max(1, size.z / 1.7));
      this.invalidate();
      return;
    }
    if (!this.look || !this.catalog) return;
    const solid = () => buildFigure(this.look, this.catalog, { material, outline, held: this.held });
    const paper = () => { const figure = buildFigure(this.look, this.catalog, { material: 'paper', outline: 'sticker', held: this.held }); figure.root.scale.z = 0.03; return figure; };
    const figures = shape === 'paper' ? [paper()] : shape === 'both' ? [paper(), solid()] : [solid()];
    const spread = figures.length > 1 ? 0.78 : 0;
    figures.forEach((figure, index) => {
      figure.root.position.x = figures.length > 1 ? (index ? spread : -spread) : 0;
      this.scene.add(figure.root);
      const shadow = new THREE.Mesh(new THREE.CircleGeometry(0.46, 40), this.shadowMaterial);
      shadow.rotation.x = -Math.PI / 2;
      shadow.position.set(figure.root.position.x, 0.004, 0);
      shadow.renderOrder = -2;
      this.shadows.add(shadow);
    });
    this.figures = figures;
    this.pedestal.scale.x = figures.length > 1 ? 1.7 : 1;
    this.invalidate();
  }

  /** Moves the camera to a named view. */
  setAngle(name, instant = false) {
    const [azimuth, elevation] = ANGLES[name] || ANGLES.front;
    const figure = this.kind !== 'model';
    const whole = this.base || BODY;
    // A model has no face to close in on; "face" simply moves nearer.
    const base = name === 'face' ? (figure ? FACE : { target: whole.target, distance: whole.distance * 0.62 }) : whole;
    const wide = figure && this.style.shape === 'both';
    const target = name === 'face' && wide ? [0.78, FACE.target[1], 0] : base.target;
    const distance = base.distance * (wide && name !== 'face' ? 1.24 : 1);
    this.angle = name;
    // Turn the short way round.
    const turn = ((azimuth - this.view.azimuth + 540) % 360) - 180;
    this.goal = { azimuth: this.view.azimuth + turn, elevation, distance, target: [...target] };
    if (instant || reducedMotion()) { Object.assign(this.view, this.goal); this.goal = null; }
    this.invalidate();
  }

  setPlaying(playing) {
    this.playing = playing;
    this.invalidate();
  }

  invalidate() {
    if (this.frameRequested) return;
    this.frameRequested = true;
    requestAnimationFrame((now) => this.frame(now));
  }

  frame(now) {
    this.frameRequested = false;
    const dt = Math.min(0.05, (now - (this.last || now)) / 1000);
    this.last = now;
    let busy = false;

    if (this.goal) {
      const k = 1 - Math.exp(-dt * 11);
      let far = 0;
      for (const key of ['azimuth', 'elevation', 'distance']) {
        this.view[key] += (this.goal[key] - this.view[key]) * k;
        far = Math.max(far, Math.abs(this.goal[key] - this.view[key]));
      }
      this.view.target = this.view.target.map((value, i) => value + (this.goal.target[i] - value) * k);
      if (far < 0.02) { Object.assign(this.view, this.goal); this.goal = null; } else busy = true;
    }

    if (this.poseT < 1) {
      this.poseT = Math.min(1, this.poseT + dt / 0.24);
      const eased = 1 - (1 - this.poseT) ** 3;
      this.pose = mixPose(this.poseFrom, this.poseTo, eased);
      busy = busy || this.poseT < 1;
    } else {
      this.pose = this.poseTo;
    }
    let pose = this.pose;
    const motion = this.look?.motion;
    if (motion && this.playing && this.style.quality !== 'low') {
      pose = movePose(pose, motion, (now - this.started) / 1000);
      busy = true;
    }
    for (const figure of this.figures) figure.pose(pose);

    // A narrow stage (a phone held upright) steps back so the figure's width still fits.
    const fit = Math.max(1, 0.86 / this.camera.aspect);
    place(this.camera, this.view.target, this.view.distance * fit, this.view.azimuth, this.view.elevation);
    this.renderer.render(this.scene, this.camera);
    this.last = busy ? now : 0;
    if (busy) this.invalidate();
  }
}

/* ---------- thumbnails ---------- */

// How each kind of thumbnail is framed: what the camera looks at, and from where.
const FRAMES = {
  body: { target: [0, 1.04, 0], distance: 5.5, azimuth: 0, elevation: 6 },
  head: { target: [0, 1.6, 0], distance: 2.75, azimuth: 0, elevation: 3 },
  hair: { target: [0, 1.64, 0], distance: 3.1, azimuth: 28, elevation: 6 },
  top: { target: [0, 0.94, 0], distance: 3.5, azimuth: 0, elevation: 4 },
  outer: { target: [0, 0.82, 0], distance: 4.4, azimuth: 0, elevation: 4 },
  bottom: { target: [0, 0.36, 0], distance: 3.6, azimuth: 0, elevation: 4 },
  shoes: { target: [0, 0.1, 0.05], distance: 2.3, azimuth: 36, elevation: 14 },
  hat: { target: [0, 1.74, 0], distance: 4.1, azimuth: 26, elevation: 8 },
  glasses: { target: [0, 1.6, 0], distance: 3.3, azimuth: 16, elevation: 2 },
  mask: { target: [0, 1.56, 0], distance: 3.3, azimuth: 16, elevation: 2 },
  bag: { target: [0, 0.86, 0], distance: 4.4, azimuth: 18, elevation: 6 },
  back: { target: [0, 0.9, 0], distance: 4.6, azimuth: 152, elevation: 8 },
  neck: { target: [0, 1.02, 0], distance: 2.9, azimuth: 0, elevation: 4 },
  hand: { target: [-0.3, 1.02, 0.2], distance: 2.7, azimuth: -22, elevation: 8 },
  tall: { target: [-0.3, 1.36, 0], distance: 6.6, azimuth: 0, elevation: 6 },
};

let bench = null;

/** A small offscreen renderer shared by every thumbnail and capture. */
function workbench() {
  if (bench) return bench;
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
  renderer.setClearColor(0x000000, 0);
  renderer.setPixelRatio(1);
  const scene = new THREE.Scene();
  addLights(scene);
  bench = { renderer, scene, camera: new THREE.PerspectiveCamera(FOV, 1, 0.1, 60) };
  return bench;
}

/** Draws one picture of a subject (`{ look, held }` or `{ model }`) onto a 2D canvas. */
function renderTo(target, subject, catalog, { frame = 'body', ghost = false, pose = null, azimuth = null, elevation = null, sprite = false } = {}) {
  const { renderer, scene, camera } = workbench();
  renderer.setSize(target.width, target.height, false);
  camera.aspect = target.width / target.height;
  camera.updateProjectionMatrix();
  let figure;
  let spec = FRAMES[frame] || FRAMES.body;
  if (subject.model) {
    figure = buildModel(subject.model);
    spec = { ...frameOf(figure.bounds, camera.aspect, 0.74), azimuth: 28, elevation: 12 };
  } else {
    figure = buildFigure(subject.look, catalog, { material: 'cloth', outline: 'none', ghost, held: subject.held });
    figure.pose(poseOf(pose || subject.look.pose || 'idle'));
  }
  if (sprite) {
    // A Stage sprite is a square the asset fills: a figure stands on its lower edge, a
    // model sits in the middle. That is the box the Stage's footprint expects.
    const span = 2 * Math.tan((FOV * DEG) / 2);
    if (subject.model) {
      const size = figure.bounds.getSize(new THREE.Vector3());
      const centre = figure.bounds.getCenter(new THREE.Vector3());
      spec = { target: [centre.x, centre.y, centre.z], distance: (Math.max(size.x, size.y) * 1.02) / span, azimuth: 0, elevation: 0 };
    } else {
      spec = { target: [0, 1.15, 0], distance: 2.3 / span, azimuth: 0, elevation: 0 };
    }
  }
  scene.add(figure.root);
  place(camera, spec.target, spec.distance, azimuth ?? spec.azimuth, elevation ?? spec.elevation);
  renderer.render(scene, camera);
  const ctx = target.getContext('2d');
  ctx.clearRect(0, 0, target.width, target.height);
  ctx.drawImage(renderer.domElement, 0, 0);
  scene.remove(figure.root);
  figure.dispose();
}

const cache = new Map();
const queue = [];
let draining = false;
const THUMB = 176;

function drain() {
  draining = false;
  const started = performance.now();
  while (queue.length && performance.now() - started < 10) {
    const job = queue.shift();
    let image = cache.get(job.key);
    if (!image) {
      image = document.createElement('canvas');
      image.width = image.height = THUMB;
      try { renderTo(image, job.subject, job.catalog, job.options); } catch (error) { console.error(error); continue; }
      cache.set(job.key, image);
      if (cache.size > 400) cache.delete(cache.keys().next().value);
    }
    if (job.canvas.isConnected) job.canvas.getContext('2d').drawImage(image, 0, 0);
  }
  if (queue.length) schedule();
}
function schedule() {
  if (draining) return;
  draining = true;
  requestAnimationFrame(drain);
}

/**
 * A square thumbnail of a look. It is drawn at once when cached, otherwise within the
 * next frames; work is spread out so a grid of sixty parts does not freeze the page.
 */
export function thumbnail(look, catalog, options = {}) {
  return subjectThumbnail({ look, held: options.held }, catalog, options);
}

/** The same for an asset's 3D shape recipe. */
export const modelThumbnail = (model) => subjectThumbnail({ model }, null, {});

function subjectThumbnail(subject, catalog, options) {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = THUMB;
  canvas.className = 'thumb-canvas';
  canvas.setAttribute('aria-hidden', 'true');
  const key = JSON.stringify([subject, options]);
  const ready = cache.get(key);
  if (ready) canvas.getContext('2d').drawImage(ready, 0, 0);
  else { queue.push({ key, subject, catalog, options, canvas }); schedule(); }
  return canvas;
}

/**
 * A picture of a subject as an image address, for the Stage's SVG sprites. Cached per
 * subject, pose and direction; the cache is bounded and old addresses are released.
 */
const sprites = new Map();
export function spriteUrl(subject, catalog, { pose = null, azimuth = 0, size = 384 } = {}) {
  const key = JSON.stringify([subject, pose, azimuth]);
  const known = sprites.get(key);
  if (known) return known;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = size;
  try { renderTo(canvas, subject, catalog, { pose, azimuth, sprite: true }); } catch (error) { console.error(error); return ''; }
  // A short blob address instead of a long data URL: the Stage sets it on every redraw.
  const bytes = Uint8Array.from(atob(canvas.toDataURL('image/png').split(',')[1]), (char) => char.charCodeAt(0));
  const url = URL.createObjectURL(new Blob([bytes], { type: 'image/png' }));
  if (sprites.size > 160) {
    const [oldest, address] = sprites.entries().next().value;
    URL.revokeObjectURL(address);
    sprites.delete(oldest);
  }
  sprites.set(key, url);
  return url;
}

/** PNG reference views of a subject, for the asset's reference images and thumbnail. */
export async function captureViews(subject, catalog, views, size = 768) {
  const shots = [];
  for (const view of views) {
    const [azimuth, elevation] = ANGLES[view] || ANGLES.front;
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = size;
    renderTo(canvas, subject, catalog, { frame: 'body', azimuth, elevation });
    const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'));
    if (blob) shots.push({ view, blob });
  }
  return shots;
}

export function webglAvailable() {
  try {
    const canvas = document.createElement('canvas');
    return !!(canvas.getContext('webgl2') || canvas.getContext('webgl'));
  } catch { return false; }
}
