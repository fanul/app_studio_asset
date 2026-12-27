// The modular figure. A small rig of rotating segments carries every catalogue part,
// and each part is built from primitive shapes: no model files, a part is a few lines
// of geometry. The catalogue (ids, slots, default colours) comes from the server; this
// file only knows how each `shape` + `params` is drawn.

import * as THREE from '../vendor/three/three.module.js';

const DEG = Math.PI / 180;
const TAU = Math.PI * 2;
const HEAD = { y: 0.36, r: 0.4, scale: [1, 0.94, 0.95] };
const DIM = { hip: 0.6, shoulderX: 0.27, shoulderY: 0.5, upper: 0.25, fore: 0.23, arm: 0.07, hipX: 0.115, thigh: 0.27, shin: 0.27, leg: 0.092, ankle: 0.06 };
// The measures above and the torso widths below describe the figure being built right
// now: `shapeBody` sets them from the look's build before any part is made. Building is
// synchronous, so two figures never share them half-way.
let TORSO_X = 1.12;
let TORSO_Z = 0.8;
let BELLY = 0;

/** Sets the body measures for a build from -50 (very thin) to 50 (very heavy). */
function shapeBody(build) {
  const t = Math.max(-50, Math.min(50, Number(build) || 0)) / 50;
  const heavy = Math.max(0, t);
  const thin = Math.min(0, t);
  TORSO_X = 1.12 * (1 + 0.3 * heavy + 0.1 * thin);
  TORSO_Z = 0.8 * (1 + 0.62 * heavy + 0.16 * thin);
  BELLY = 0.24 * heavy;
  DIM.arm = 0.07 * (1 + 0.42 * heavy + 0.14 * thin);
  DIM.leg = 0.092 * (1 + 0.5 * heavy + 0.14 * thin);
  DIM.shoulderX = 0.27 * (1 + 0.26 * heavy + 0.06 * thin);
  DIM.hipX = 0.115 * (1 + 0.42 * heavy);
  HEAD.scale = [1 + 0.07 * heavy + 0.03 * thin, 0.94, 0.95 + 0.03 * heavy];
  // A wide body needs the arms and legs held further out, or they sink into it.
  return { minRaise: 8 + 26 * heavy, minSpread: 2 + 7 * heavy };
}
/** How much wider and deeper than average the torso is. */
const wide = () => TORSO_X / 1.12;
const deep = () => TORSO_Z / 0.8;
const INK = '#2A211C';
const GHOST = '#E7E0D2';

/* ---------- geometry helpers ---------- */

/** Merges vertices that share a position so normals are smooth across the whole shape. */
function weld(geometry) {
  const position = geometry.getAttribute('position');
  const seen = new Map();
  const points = [];
  const index = [];
  const source = geometry.index;
  const count = source ? source.count : position.count;
  for (let i = 0; i < count; i += 1) {
    const at = source ? source.getX(i) : i;
    const x = position.getX(at), y = position.getY(at), z = position.getZ(at);
    const key = `${Math.round(x * 1e4)},${Math.round(y * 1e4)},${Math.round(z * 1e4)}`;
    let id = seen.get(key);
    if (id === undefined) { id = points.length / 3; seen.set(key, id); points.push(x, y, z); }
    index.push(id);
  }
  const welded = new THREE.BufferGeometry();
  welded.setAttribute('position', new THREE.Float32BufferAttribute(points, 3));
  welded.setIndex(index);
  welded.computeVertexNormals();
  geometry.dispose();
  return welded;
}

const ball = (r, [sx, sy, sz] = [1, 1, 1], detail = 20) => {
  const g = new THREE.SphereGeometry(r, detail, Math.round(detail * 0.7));
  g.scale(sx, sy, sz);
  return g;
};
/** A capsule hanging from its joint: from the origin down to (0, -length, 0). */
const limb = (r, length) => {
  const g = new THREE.CapsuleGeometry(r, length, 6, 16);
  g.translate(0, -length / 2, 0);
  return g;
};
const cyl = (top, bottom, height, open = false, segments = 24) => new THREE.CylinderGeometry(top, bottom, height, segments, 1, open);
const torus = (radius, tube, arc = TAU, segments = 28) => new THREE.TorusGeometry(radius, tube, 8, segments, arc);
const tube = (points, radius, segments = 20) => new THREE.TubeGeometry(new THREE.CatmullRomCurve3(points.map((p) => new THREE.Vector3(...p))), segments, radius, 6, false);

/** A box with rounded edges, centred on the origin. */
function rbox(w, h, d, r = Math.min(w, h, d) * 0.3) {
  r = Math.max(0.001, Math.min(r, w / 2 - 0.001, h / 2 - 0.001, d / 2 - 0.001));
  const x = w / 2 - r, y = h / 2 - r;
  const shape = new THREE.Shape();
  shape.moveTo(-x, -y); shape.lineTo(x, -y); shape.lineTo(x, y); shape.lineTo(-x, y); shape.closePath();
  const g = new THREE.ExtrudeGeometry(shape, { depth: d - 2 * r, bevelEnabled: true, bevelThickness: r, bevelSize: r, bevelSegments: 3, curveSegments: 1 });
  g.translate(0, 0, -(d - 2 * r) / 2);
  return weld(g);
}

/** A flat outline extruded to a thin plate (ties, wrench heads). */
function plate(outline, depth) {
  const shape = new THREE.Shape();
  outline.forEach(([x, y], i) => (i ? shape.lineTo(x, y) : shape.moveTo(x, y)));
  shape.closePath();
  const g = new THREE.ExtrudeGeometry(shape, { depth, bevelEnabled: false });
  g.translate(0, 0, -depth / 2);
  return g;
}

/** Part of a sphere, in head space: `around` is the half-angle left and right of `facing`. */
function headPatch(r, { facing = 0, around = Math.PI, top = 0, bottom = Math.PI, detail = 28 }) {
  // SphereGeometry puts phi = PI/2 at +z (the face); `facing` turns that towards +x.
  const g = new THREE.SphereGeometry(r, detail, Math.max(4, Math.round(detail * 0.6)), Math.PI / 2 - facing - around, around * 2, top, bottom - top);
  return inHead(g);
}
function inHead(g) {
  g.scale(...HEAD.scale);
  g.translate(0, HEAD.y, 0);
  return g;
}

// Torso profile as [height above the hips, radius]; the lathe is then widened in x.
const TORSO = [[-0.1, 0.15], [-0.05, 0.215], [0.03, 0.235], [0.22, 0.235], [0.4, 0.232], [0.5, 0.205], [0.565, 0.14], [0.6, 0.08]];

function torsoR(y) {
  // A heavy build carries a belly: the profile swells around the waist.
  const belly = 1 + BELLY * Math.exp(-(((y - 0.14) / 0.2) ** 2));
  if (y <= TORSO[0][0]) return TORSO[0][1] * belly;
  for (let i = 1; i < TORSO.length; i += 1) {
    const [y0, r0] = TORSO[i - 1];
    const [y1, r1] = TORSO[i];
    if (y <= y1) return (r0 + ((r1 - r0) * (y - y0)) / (y1 - y0)) * belly;
  }
  return TORSO.at(-1)[1];
}

/** Where the front of the torso is at height `y`, `x` off centre. */
function frontZ(y, x = 0, off = 0) {
  const r = torsoR(y) + off;
  const reach = Math.min(0.98, Math.abs(x) / (r * TORSO_X));
  return r * TORSO_Z * Math.sqrt(1 - reach * reach);
}

/**
 * A shell around the torso between two heights, `off` outside the body.
 * `gap` opens the front, `arc` = [from, length] keeps only part of the turn (aprons),
 * `flare` keeps the width below the waist and widens it (coats), `closed` seals the bottom.
 */
function torsoShell(off, yMin, yMax, { gap = 0, arc = null, flare = null, closed = false, collar = true } = {}) {
  const radius = (y) => (flare !== null && y < 0.03 ? Math.max(torsoR(y), 0.235 + (0.03 - y) * flare) : torsoR(y)) + off;
  const points = [];
  if (closed) points.push(new THREE.Vector2(0.001, yMin - 0.012));
  else points.push(new THREE.Vector2(Math.max(0.02, radius(yMin) - 0.018), yMin + 0.004));
  const steps = 14;
  for (let i = 0; i <= steps; i += 1) {
    const y = yMin + ((yMax - yMin) * i) / steps;
    points.push(new THREE.Vector2(radius(y), y));
  }
  if (collar) points.push(new THREE.Vector2(Math.max(0.05, radius(yMax) - 0.03), yMax + 0.012));
  const [from, length] = arc || [gap / 2, TAU - gap];
  const g = new THREE.LatheGeometry(points, arc ? 16 : 36, from, length);
  g.scale(TORSO_X, 1, TORSO_Z);
  return g;
}

/* ---------- colour and pattern ---------- */

function shade(hex, amount) {
  const color = new THREE.Color(hex);
  const hsl = {};
  color.getHSL(hsl);
  color.setHSL(hsl.h, hsl.s, Math.min(0.96, Math.max(0.04, hsl.l + amount)));
  return `#${color.getHexString()}`;
}

function patternTexture(kind, main, accent) {
  const canvas = document.createElement('canvas');
  canvas.width = 512;
  canvas.height = 256;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = main;
  ctx.fillRect(0, 0, 512, 256);
  ctx.fillStyle = accent;
  ctx.strokeStyle = accent;
  let repeat = [1, 1];
  if (kind === 'stripes') {
    for (let i = 0; i < 6; i += 1) ctx.fillRect(0, i * 42.67 + 8, 512, 18);
  } else if (kind === 'plaid') {
    repeat = [6, 3];
    ctx.globalAlpha = 0.55;
    ctx.fillRect(0, 96, 512, 64);
    ctx.fillRect(192, 0, 128, 256);
    ctx.globalAlpha = 1;
    ctx.fillRect(0, 28, 512, 8);
    ctx.fillRect(60, 0, 16, 256);
    ctx.fillRect(0, 220, 512, 8);
    ctx.fillRect(436, 0, 16, 256);
  } else if (kind === 'batik') {
    repeat = [7, 3];
    ctx.lineWidth = 14;
    for (const [x, y] of [[128, 64], [384, 64], [0, 192], [256, 192], [512, 192]]) {
      ctx.beginPath(); ctx.ellipse(x, y, 92, 40, 0, 0, TAU); ctx.stroke();
      ctx.beginPath(); ctx.ellipse(x, y, 26, 12, 0, 0, TAU); ctx.fill();
    }
    for (const [x, y] of [[0, 64], [256, 64], [512, 64], [128, 192], [384, 192]]) { ctx.beginPath(); ctx.ellipse(x, y, 18, 9, 0, 0, TAU); ctx.fill(); }
  } else if (kind === 'number') {
    ctx.font = '700 104px "Bricolage Grotesque", "Inter", system-ui, sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText('10', 256, 112);
    ctx.fillRect(0, 232, 512, 14);
  }
  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.wrapS = texture.wrapT = THREE.RepeatWrapping;
  texture.repeat.set(...repeat);
  // The lathe seam is at the front; shift half a turn so the canvas centre faces forward.
  if (kind === 'number') texture.offset.x = 0.5;
  texture.anisotropy = 4;
  return texture;
}

let toonRamp = null;
function ramp() {
  if (!toonRamp) {
    toonRamp = new THREE.DataTexture(new Uint8Array([110, 190, 255]), 3, 1, THREE.RedFormat);
    toonRamp.minFilter = toonRamp.magFilter = THREE.NearestFilter;
    toonRamp.needsUpdate = true;
  }
  return toonRamp;
}

const HULL = { sticker: { color: 0xffffff, width: 0.034 }, parts: { color: 0x241d17, width: 0.011 } };

function hullMaterial(mode) {
  const { color, width } = HULL[mode];
  const sticker = mode === 'sticker';
  // Sticker: drawn first without writing depth, so the body covers everything but the rim
  // of the whole silhouette. Parts: classic inverted hull, a thin line around each piece.
  const material = new THREE.MeshBasicMaterial({ color, side: sticker ? THREE.DoubleSide : THREE.BackSide, depthWrite: !sticker });
  material.onBeforeCompile = (shader) => {
    shader.vertexShader = shader.vertexShader.replace('#include <begin_vertex>', `#include <begin_vertex>\n\ttransformed += normalize( normal ) * ${width.toFixed(4)};`);
  };
  material.customProgramCacheKey = () => `hull-${mode}`;
  return material;
}

/** Materials and meshes for one figure, in one visual style. */
class Kit {
  constructor(style) {
    this.style = style;
    this.materials = new Map();
    this.hull = HULL[style.outline] ? hullMaterial(style.outline) : null;
    this.hooks = [];
  }

  mat(color, { map = null, gloss = false, side = THREE.FrontSide, opacity = 1 } = {}) {
    const key = `${color}|${map ? map.uuid : ''}|${gloss}|${side}|${opacity}`;
    let material = this.materials.get(key);
    if (material) return material;
    const base = { color: map ? '#ffffff' : color, map, side, transparent: opacity < 1, opacity };
    const kind = this.style.material;
    if (kind === 'paper') material = new THREE.MeshBasicMaterial(base);
    else if (kind === 'toon') material = new THREE.MeshToonMaterial({ ...base, gradientMap: ramp() });
    else if (kind === 'vinyl') material = new THREE.MeshPhysicalMaterial({ ...base, roughness: 0.32, clearcoat: 0.75, clearcoatRoughness: 0.28 });
    else if (kind === 'clay') material = new THREE.MeshStandardMaterial({ ...base, color: map ? '#ffffff' : `#${new THREE.Color(color).lerp(new THREE.Color('#B9A58E'), 0.14).getHexString()}`, roughness: 1 });
    else material = new THREE.MeshStandardMaterial({ ...base, roughness: gloss ? 0.36 : 0.86 });
    this.materials.set(key, material);
    return material;
  }

  /** Adds a mesh to a rig segment. `hull: false` leaves small details out of the outline. */
  add(parent, geometry, material, { p = [0, 0, 0], r = [0, 0, 0], hull = true } = {}) {
    const mesh = new THREE.Mesh(geometry, material);
    mesh.position.set(...p);
    mesh.rotation.set(...r);
    if (this.hull && hull && !material.transparent) {
      const outline = new THREE.Mesh(geometry, this.hull);
      outline.renderOrder = this.style.outline === 'sticker' ? -1 : 0;
      outline.userData.hull = true;
      mesh.add(outline);
    }
    parent.add(mesh);
    return mesh;
  }
}

/* ---------- rig ---------- */

function createRig() {
  const group = (parent, p = [0, 0, 0]) => { const g = new THREE.Group(); g.position.set(...p); parent.add(g); return g; };
  const root = new THREE.Group();
  const body = group(root, [0, DIM.hip, 0]);
  const pelvis = group(body);
  const spine = group(body);
  const head = group(spine, [0, 0.6, 0]);
  const rig = { root, body, pelvis, spine, head, arms: {}, legs: {} };
  for (const [key, side] of [['L', 1], ['R', -1]]) {
    const upper = group(spine, [side * DIM.shoulderX, DIM.shoulderY, 0]);
    upper.rotation.order = 'ZXY';
    const fore = group(upper, [0, -DIM.upper, 0]);
    const hand = group(fore, [0, -DIM.fore - 0.035, 0]);
    rig.arms[key] = { upper, fore, hand, side };
    const thigh = group(body, [side * DIM.hipX, 0, 0]);
    const shin = group(thigh, [0, -DIM.thigh, 0]);
    const foot = group(shin, [0, -DIM.shin, 0]);
    const sole = group(foot, [0, -DIM.ankle, 0.04]);
    rig.legs[key] = { thigh, shin, foot, sole, side };
  }
  // Whatever a hand holds stays upright: these groups are counter-rotated every frame.
  rig.grip = group(rig.arms.R.hand);
  rig.gripL = group(rig.arms.L.hand);
  rig.limits = { minRaise: 8, minSpread: 2 };
  return rig;
}

/* ---------- poses ---------- */

// arm: [raise, swing, twist, bend]   leg: [swing, spread, knee]
// spine: [lean, twist, tilt]   head: [nod, turn, tilt]   body: [lift, yaw]
const REST = { armL: [8, 0, 0, 6], armR: [8, 0, 0, 6], legL: [0, 2, 0], legR: [0, 2, 0], spine: [0, 0, 0], head: [0, 0, 0], body: [0, 0] };

const POSES = {
  idle: {},
  wave: { armL: [118, 0, 90, 70], head: [0, 0, 6], spine: [0, 0, -2] },
  think: { armR: [10, 50, -24, 134], armL: [6, 14, -80, 92], head: [4, -8, 8] },
  surprised: { armL: [64, 8, 90, 55], armR: [64, 8, 90, 55], spine: [-6, 0, 0], head: [-6, 0, 0] },
  point: { armL: [98, 0, 0, 4], head: [0, 22, 0], spine: [0, 6, 0] },
  'arms-out': { armL: [88, 0, 0, 4], armR: [88, 0, 0, 4] },
  scratch: { armL: [140, 0, 90, 118], head: [4, 0, -8] },
  hold: { armR: [6, 42, 0, 72] },
  phone: { armR: [8, 52, -18, 116], head: [12, -6, 0] },
  hips: { armL: [40, -6, -90, 104], armR: [40, -6, -90, 104], spine: [-2, 0, 0] },
  cheer: { armL: [152, 0, 90, 18], armR: [152, 0, 90, 18], head: [-8, 0, 0] },
  walk: { legL: [26, 2, 8], legR: [-20, 2, 26], armL: [8, -24, 0, 22], armR: [8, 28, 0, 26], spine: [4, 0, 0] },
  run: { legL: [48, 2, 62], legR: [-34, 2, 58], armL: [10, -42, 0, 88], armR: [10, 52, 0, 88], spine: [14, 0, 0], head: [-8, 0, 0] },
  bow: { spine: [36, 0, 0], head: [12, 0, 0], armL: [6, 12, 0, 8], armR: [6, 12, 0, 8] },
  salute: { armR: [112, 0, 90, 132], head: [-2, 0, 0] },
  shrug: { armL: [26, 6, -20, 96], armR: [26, 6, -20, 96], head: [0, 0, 8] },
  carry: { armL: [4, 38, -12, 78], armR: [4, 38, -12, 78] },
  crossed: { armL: [10, 26, -68, 104], armR: [10, 22, -68, 100], spine: [-2, 0, 0] },
};

const KEYS = Object.keys(REST);
export const poseOf = (id) => Object.fromEntries(KEYS.map((key) => [key, [...(POSES[id]?.[key] || REST[key])]]));
export const mixPose = (from, to, t) => Object.fromEntries(KEYS.map((key) => [key, from[key].map((value, i) => value + (to[key][i] - value) * t)]));

/** A looping motion, as an adjustment of `pose` at time `t` (seconds). */
export function movePose(pose, motion, t) {
  const next = Object.fromEntries(KEYS.map((key) => [key, [...pose[key]]]));
  const wave = (period, phase = 0) => Math.sin((t / period + phase) * TAU);
  if (motion === 'breathe') {
    const s = wave(3.2);
    next.armL[0] += 1.6 * s; next.armR[0] += 1.6 * s; next.spine[0] -= 0.8 * s; next.head[0] -= 1.2 * s; next.body[0] += 0.006 * s;
  } else if (motion === 'sway') {
    const s = wave(2.4);
    next.spine[2] += 5 * s; next.head[2] -= 3 * s; next.body[1] += 7 * wave(4.8);
  } else if (motion === 'wave') {
    next.armL = [118, 0, 90, 72 + 24 * wave(0.62)]; next.head[2] += 6;
  } else if (motion === 'nod') {
    next.head[0] += 9 * wave(1.1);
  } else if (motion === 'hop') {
    const p = (t % 1) / 0.62;
    const up = p < 1 ? Math.sin(p * Math.PI) : 0;
    next.body[0] += 0.2 * up;
    for (const leg of ['legL', 'legR']) { next[leg][0] += 10 * (1 - up); next[leg][2] += 20 * (1 - up); }
    next.armL[0] += 34 * up; next.armR[0] += 34 * up;
  } else if (motion === 'walk') {
    const s = wave(1);
    next.legL = [26 * s, 2, 6 + 30 * Math.max(0, -s)]; next.legR = [-26 * s, 2, 6 + 30 * Math.max(0, s)];
    next.armL[1] = -24 * s; next.armR[1] += 24 * s; next.armL[3] = 22; next.spine[0] += 3;
  } else if (motion === 'turn') {
    next.body[1] += ((t % 7) / 7) * 360;
  }
  return next;
}

function applyPose(rig, pose) {
  for (const key of ['L', 'R']) {
    const arm = rig.arms[key];
    const [raised, swing, twist, bend] = pose[`arm${key}`];
    const raise = Math.max(raised, rig.limits.minRaise);
    arm.upper.rotation.set(-swing * DEG, twist * arm.side * DEG, raise * arm.side * DEG);
    arm.fore.rotation.x = -bend * DEG;
    const leg = rig.legs[key];
    const [stride, spreading, knee] = pose[`leg${key}`];
    const spread = Math.max(spreading, rig.limits.minSpread);
    leg.thigh.rotation.set(-stride * DEG, 0, spread * leg.side * DEG);
    leg.shin.rotation.x = knee * DEG;
    // Keep the foot roughly level so a lifted leg does not point its toes at the floor.
    leg.foot.rotation.x = (stride - knee) * 0.6 * DEG;
  }
  rig.spine.rotation.set(pose.spine[0] * DEG, pose.spine[1] * DEG, pose.spine[2] * DEG);
  rig.head.rotation.set(pose.head[0] * DEG, pose.head[1] * DEG, pose.head[2] * DEG);
  rig.body.rotation.y = pose.body[1] * DEG;

  // Stand on the ground: whichever sole is lowest touches y = 0.
  rig.body.position.y = DIM.hip;
  rig.root.updateWorldMatrix(true, true);
  const at = new THREE.Vector3();
  let lowest = Infinity;
  for (const key of ['L', 'R']) lowest = Math.min(lowest, rig.root.worldToLocal(rig.legs[key].sole.getWorldPosition(at)).y);
  rig.body.position.y = DIM.hip - lowest + pose.body[0];

  // Counter-rotate the grip so a held thing keeps the body's own upright orientation. This
  // is worked out from the joint rotations alone, so it also holds for the flattened
  // paper figure, whose world matrix is not a pure rotation.
  for (const [grip, arm] of [[rig.grip, rig.arms.R], [rig.gripL, rig.arms.L]]) {
    grip.quaternion.copy(rig.spine.quaternion).multiply(arm.upper.quaternion).multiply(arm.fore.quaternion).invert();
  }
  rig.root.updateWorldMatrix(true, true);
}

/* ---------- face ---------- */

// eyes and brows may be one value for both sides, or [screen-left, screen-right].
const FACES = {
  neutral: { eyes: 'dot', brow: [0, 0], mouth: 'smile' },
  happy: { eyes: 'dot', brow: [0, 2], mouth: 'smile-big', blush: true },
  joy: { eyes: 'happy', brow: [0, 4], mouth: 'grin', blush: true },
  relieved: { eyes: 'closed', brow: [8, 1], mouth: 'smile' },
  smug: { eyes: 'half', brow: [[-10, 0], [4, 3]], mouth: 'smirk' },
  wink: { eyes: ['dot', 'happy'], brow: [[0, 3], [0, 0]], mouth: 'smile-big', blush: true },
  focused: { eyes: 'dot', brow: [-14, -2], mouth: 'flat' },
  thinking: { eyes: 'up', brow: [[-8, -1], [10, 4]], mouth: 'skew' },
  surprised: { eyes: 'wide', brow: [0, 8], mouth: 'open' },
  worried: { eyes: 'dot', brow: [16, 2], mouth: 'wavy', sweat: true },
  panic: { eyes: 'tiny', brow: [20, 7], mouth: 'big-open', sweat: true },
  sad: { eyes: 'dot', brow: [18, 0], mouth: 'frown' },
  angry: { eyes: 'dot', brow: [-22, -4], mouth: 'frown' },
  sleepy: { eyes: 'line', brow: [4, -2], mouth: 'small-open' },
};

function drawEye(ctx, kind, x, y, u) {
  const ellipse = (rx, ry, dx = 0, dy = 0) => { ctx.beginPath(); ctx.ellipse(x + dx, y + dy, rx * u, ry * u, 0, 0, TAU); };
  const arc = (lift) => { ctx.beginPath(); ctx.moveTo(x - 4.2 * u, y + lift * 0.3 * u); ctx.quadraticCurveTo(x, y - lift * u, x + 4.2 * u, y + lift * 0.3 * u); ctx.lineWidth = 2.4 * u; ctx.stroke(); };
  const glint = (dx, dy) => { ctx.save(); ctx.fillStyle = '#fff'; ellipse(1, 1, dx * u, dy * u); ctx.fill(); ctx.restore(); };
  if (kind === 'happy') arc(5);
  else if (kind === 'closed') arc(-4.5);
  else if (kind === 'line') { ctx.beginPath(); ctx.moveTo(x - 4.2 * u, y + 0.6 * u); ctx.lineTo(x + 4.2 * u, y + 0.6 * u); ctx.lineWidth = 2.4 * u; ctx.stroke(); }
  else if (kind === 'wide' || kind === 'tiny') {
    ctx.save(); ctx.fillStyle = '#fff'; ellipse(5.2, 5.8); ctx.fill(); ctx.lineWidth = 1.3 * u; ctx.stroke(); ctx.restore();
    const pupil = kind === 'wide' ? 2.5 : 1.5;
    ellipse(pupil, pupil); ctx.fill();
  } else if (kind === 'half') {
    ctx.save(); ctx.beginPath(); ctx.rect(x - 6 * u, y - 0.4 * u, 12 * u, 8 * u); ctx.clip(); ellipse(3.3, 4.3); ctx.fill(); ctx.restore();
    ctx.beginPath(); ctx.moveTo(x - 4.6 * u, y - 0.4 * u); ctx.lineTo(x + 4.6 * u, y - 0.4 * u); ctx.lineWidth = 1.9 * u; ctx.stroke();
  } else if (kind === 'up') { ellipse(3.2, 4.2, 1.2 * u, -1.6 * u); ctx.fill(); glint(0.2, -3); }
  else { ellipse(3.2, 4.2); ctx.fill(); glint(-1, -1.5); }
}

function drawMouth(ctx, kind, x, y, u) {
  const curve = (half, ends, mid) => { ctx.beginPath(); ctx.moveTo(x - half * u, y + ends * u); ctx.quadraticCurveTo(x, y + mid * u, x + half * u, y + ends * u); };
  ctx.lineWidth = 2.2 * u;
  if (kind === 'smile') { curve(5.5, -1, 4.5); ctx.stroke(); }
  else if (kind === 'smile-big') { curve(7.5, -1.5, 7.5); ctx.stroke(); }
  else if (kind === 'grin') { curve(8, -2, 11); ctx.closePath(); ctx.fill(); ctx.save(); ctx.fillStyle = '#E8907A'; ctx.beginPath(); ctx.ellipse(x, y + 4.4 * u, 3.4 * u, 1.9 * u, 0, 0, TAU); ctx.fill(); ctx.restore(); }
  else if (kind === 'flat') { ctx.beginPath(); ctx.moveTo(x - 5 * u, y); ctx.lineTo(x + 5 * u, y); ctx.stroke(); }
  else if (kind === 'skew') { ctx.beginPath(); ctx.moveTo(x - 5 * u, y + 1.2 * u); ctx.lineTo(x + 5 * u, y - 1.4 * u); ctx.stroke(); }
  else if (kind === 'frown') { curve(5.5, 2.5, -3.5); ctx.stroke(); }
  else if (kind === 'smirk') { ctx.beginPath(); ctx.moveTo(x - 5 * u, y + 0.5 * u); ctx.quadraticCurveTo(x + 1.5 * u, y + 3.8 * u, x + 7 * u, y - 3 * u); ctx.stroke(); }
  else if (kind === 'wavy') { ctx.beginPath(); ctx.moveTo(x - 7 * u, y); ctx.quadraticCurveTo(x - 3.5 * u, y - 3.4 * u, x, y); ctx.quadraticCurveTo(x + 3.5 * u, y + 3.4 * u, x + 7 * u, y); ctx.stroke(); }
  else { const [rx, ry] = { open: [3.4, 4.4], 'big-open': [5.6, 6.8], 'small-open': [2.4, 2.6] }[kind] || [3, 3]; ctx.beginPath(); ctx.ellipse(x, y + 1.5 * u, rx * u, ry * u, 0, 0, TAU); ctx.fill(); }
}

// Shapes that belong to the person, whatever the expression: [width, height] factors.
const EYE_SHAPES = { round: [1, 1], oval: [0.84, 1.22], almond: [1.36, 0.6], big: [1.38, 1.34], small: [0.7, 0.7], lashes: [1, 1] };
const MOUTH_SHAPES = { medium: [1, 1], small: [0.66, 0.8], wide: [1.4, 1], full: [1.06, 1.05], tooth: [1, 1] };
const LIP = '#A5463F';

function drawMarksUnder(ctx, marks, { cx, eyeY, mouthY, u, hair }) {
  const dot = (x, y, r) => { ctx.beginPath(); ctx.arc(x, y, r * u, 0, TAU); ctx.fill(); };
  if (marks.includes('blush')) {
    ctx.fillStyle = 'rgb(232 128 112 / 0.6)';
    for (const side of [-1, 1]) { ctx.beginPath(); ctx.ellipse(cx + side * 29 * u, eyeY + 9.5 * u, 5.6 * u, 3.3 * u, 0, 0, TAU); ctx.fill(); }
  }
  if (marks.includes('freckles')) {
    ctx.fillStyle = 'rgb(140 82 44 / 0.6)';
    for (const [x, y] of [[-30, 6], [-26, 9], [-22, 6.5], [-27, 12], [-19, 10], [30, 6], [26, 9], [22, 6.5], [27, 12], [19, 10], [-3, 6], [3, 6.5], [0, 9]]) dot(cx + x * u, eyeY + y * u, 0.85);
  }
  if (marks.includes('eyebags')) {
    ctx.strokeStyle = 'rgb(96 62 66 / 0.5)';
    ctx.lineWidth = 1.3 * u;
    for (const side of [-1, 1]) { ctx.beginPath(); ctx.moveTo(cx + side * 16 * u, eyeY + 6.4 * u); ctx.quadraticCurveTo(cx + side * 20 * u, eyeY + 9.4 * u, cx + side * 24.5 * u, eyeY + 6.4 * u); ctx.stroke(); }
  }
  if (marks.includes('stubble')) {
    ctx.fillStyle = 'rgb(52 44 40 / 0.4)';
    for (let row = 0; row < 7; row += 1) {
      const y = mouthY - 5 * u + row * 3.1 * u;
      const half = 21 - row * 1.9;
      for (let x = -half; x <= half; x += 2.6) dot(cx + (x + (row % 2) * 1.3) * u, y, 0.5);
    }
  }
  if (marks.includes('beard')) {
    ctx.fillStyle = hair;
    ctx.beginPath();
    ctx.moveTo(cx - 24 * u, mouthY - 9 * u);
    ctx.bezierCurveTo(cx - 25 * u, mouthY + 14 * u, cx - 9 * u, mouthY + 22 * u, cx, mouthY + 22 * u);
    ctx.bezierCurveTo(cx + 9 * u, mouthY + 22 * u, cx + 25 * u, mouthY + 14 * u, cx + 24 * u, mouthY - 9 * u);
    ctx.bezierCurveTo(cx + 15 * u, mouthY - 1 * u, cx - 15 * u, mouthY - 1 * u, cx - 24 * u, mouthY - 9 * u);
    ctx.fill();
    // Leave the lips free: the beard is cut away around the mouth.
    ctx.save();
    ctx.globalCompositeOperation = 'destination-out';
    ctx.beginPath(); ctx.ellipse(cx, mouthY + 1.5 * u, 10.5 * u, 6.2 * u, 0, 0, TAU); ctx.fill();
    ctx.restore();
  }
}

function drawMarksOver(ctx, marks, { cx, eyeY, mouthY, u, hair }) {
  if (marks.includes('moustache')) {
    ctx.fillStyle = hair;
    for (const side of [-1, 1]) {
      ctx.beginPath();
      ctx.moveTo(cx, mouthY - 6.6 * u);
      ctx.quadraticCurveTo(cx + side * 6 * u, mouthY - 9.2 * u, cx + side * 12.5 * u, mouthY - 3.4 * u);
      ctx.quadraticCurveTo(cx + side * 6 * u, mouthY - 3.6 * u, cx, mouthY - 3.2 * u);
      ctx.fill();
    }
  }
  if (marks.includes('mole')) { ctx.fillStyle = INK; ctx.beginPath(); ctx.arc(cx + 13.5 * u, mouthY - 4.6 * u, 1.25 * u, 0, TAU); ctx.fill(); }
  if (marks.includes('dimples')) {
    ctx.strokeStyle = 'rgb(110 66 48 / 0.7)';
    ctx.lineWidth = 1.3 * u;
    for (const side of [-1, 1]) { ctx.beginPath(); ctx.arc(cx + side * 10.5 * u, mouthY + 0.5 * u, 3.4 * u, side > 0 ? -0.7 : Math.PI - 0.7, side > 0 ? 0.7 : Math.PI + 0.7); ctx.stroke(); }
  }
  if (marks.includes('wrinkles')) {
    ctx.strokeStyle = 'rgb(96 60 40 / 0.5)';
    ctx.lineWidth = 1.15 * u;
    for (const [dy, half] of [[-20.5, 9], [-24.5, 6.5]]) { ctx.beginPath(); ctx.moveTo(cx - half * u, eyeY + dy * u); ctx.quadraticCurveTo(cx, eyeY + (dy - 1.6) * u, cx + half * u, eyeY + dy * u); ctx.stroke(); }
    for (const side of [-1, 1]) for (const tilt of [-1, 1]) { ctx.beginPath(); ctx.moveTo(cx + side * 27 * u, eyeY + tilt * 1.2 * u); ctx.lineTo(cx + side * 31 * u, eyeY + tilt * 3.4 * u); ctx.stroke(); }
  }
  if (marks.includes('scar')) {
    ctx.strokeStyle = 'rgb(150 66 58 / 0.85)';
    ctx.lineWidth = 1.5 * u;
    ctx.beginPath(); ctx.moveTo(cx + 25 * u, eyeY - 10 * u); ctx.lineTo(cx + 29.5 * u, eyeY + 10.5 * u); ctx.stroke();
    ctx.lineWidth = 1.05 * u;
    for (const k of [0.25, 0.5, 0.75]) { const x = cx + (25 + 4.5 * k) * u; const y = eyeY + (-10 + 20.5 * k) * u; ctx.beginPath(); ctx.moveTo(x - 2.4 * u, y + 0.6 * u); ctx.lineTo(x + 2.4 * u, y - 0.6 * u); ctx.stroke(); }
  }
  if (marks.includes('bandage')) {
    ctx.save();
    ctx.translate(cx - 27 * u, eyeY + 11.5 * u);
    ctx.rotate(-0.38);
    ctx.fillStyle = '#EBD3A8';
    ctx.strokeStyle = '#B89562';
    ctx.lineWidth = 0.7 * u;
    ctx.beginPath(); ctx.roundRect(-5.4 * u, -2.5 * u, 10.8 * u, 5 * u, 1.8 * u); ctx.fill(); ctx.stroke();
    ctx.fillStyle = '#F6E8CC';
    ctx.fillRect(-1.9 * u, -2.1 * u, 3.8 * u, 4.2 * u);
    ctx.restore();
  }
}

/**
 * Draws a face on a transparent canvas: the texture of the face patch. `expression`
 * moves the features; `face` (eye and mouth shape, marks) says what they look like.
 */
function drawFace(ctx, width, height, expression, face = {}, hair = INK) {
  const mood = FACES[expression] || FACES.neutral;
  const marks = face.marks || [];
  const u = width / 100;
  const cx = width / 2;
  const eyeY = height * 0.47;
  const mouthY = height * 0.72;
  const at = { cx, eyeY, mouthY, u, hair };
  ctx.clearRect(0, 0, width, height);
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';
  if (mood.blush && !marks.includes('blush')) {
    ctx.fillStyle = 'rgb(232 144 122 / 0.55)';
    for (const side of [-1, 1]) { ctx.beginPath(); ctx.ellipse(cx + side * 29 * u, eyeY + 9.5 * u, 5.2 * u, 3 * u, 0, 0, TAU); ctx.fill(); }
  }
  drawMarksUnder(ctx, marks, at);

  const [eyeW, eyeH] = EYE_SHAPES[face.eyes] || EYE_SHAPES.round;
  ctx.fillStyle = INK;
  ctx.strokeStyle = INK;
  [-1, 1].forEach((side, index) => {
    const x = cx + side * 20 * u;
    ctx.save();
    ctx.translate(x, eyeY);
    ctx.scale(eyeW, eyeH);
    drawEye(ctx, Array.isArray(mood.eyes) ? mood.eyes[index] : mood.eyes, 0, 0, u);
    ctx.restore();
    if (face.eyes === 'lashes') {
      ctx.lineWidth = 1.2 * u;
      for (const [dx, dy] of [[4.2, -3.6], [5.6, -1.6], [5.9, 0.6]]) { ctx.beginPath(); ctx.moveTo(x + side * 3.4 * u, eyeY + (dy + 1.6) * 0.5 * u); ctx.lineTo(x + side * (dx + 1.4) * u, eyeY + dy * u); ctx.stroke(); }
    }
    // Brow: a positive angle lifts the inner end (worried), a negative one drops it (angry).
    const [angle, raise] = Array.isArray(mood.brow[0]) ? mood.brow[index] : mood.brow;
    const y = eyeY - (10.5 + raise * 0.6 + Math.max(0, eyeH - 1) * 4) * u;
    const dx = Math.cos(angle * DEG) * 5.6 * u;
    const dy = Math.sin(angle * DEG) * 5.6 * u;
    ctx.beginPath(); ctx.moveTo(x - side * dx, y - dy); ctx.lineTo(x + side * dx, y + dy);
    ctx.lineWidth = (marks.includes('thick-brows') ? 4.4 : 2.7) * u;
    ctx.stroke();
  });

  const [mouthW, mouthH] = MOUTH_SHAPES[face.mouth] || MOUTH_SHAPES.medium;
  ctx.save();
  ctx.translate(cx, mouthY);
  ctx.scale(mouthW, mouthH);
  if (face.mouth === 'full') {
    // Full lips: the same mouth drawn once more, wider and in lip colour, underneath.
    ctx.save();
    ctx.strokeStyle = LIP;
    ctx.fillStyle = LIP;
    ctx.translate(0, 0.5 * u);
    ctx.scale(1.08, 1.5);
    drawMouth(ctx, mood.mouth, 0, 0, u * 1.25);
    ctx.restore();
  }
  drawMouth(ctx, mood.mouth, 0, 0, u);
  ctx.restore();
  if (face.mouth === 'tooth' && !['frown', 'flat', 'skew', 'wavy'].includes(mood.mouth)) {
    ctx.save();
    ctx.fillStyle = '#fff';
    ctx.lineWidth = 0.8 * u;
    ctx.beginPath(); ctx.roundRect(cx - 2.6 * u, mouthY + 0.6 * u, 5.2 * u, 4.4 * u, 1.1 * u); ctx.fill(); ctx.stroke();
    ctx.beginPath(); ctx.moveTo(cx, mouthY + 0.9 * u); ctx.lineTo(cx, mouthY + 4.8 * u); ctx.stroke();
    ctx.restore();
  }
  drawMarksOver(ctx, marks, at);
  if (mood.sweat) {
    const x = cx + 34 * u;
    const y = eyeY - 13 * u;
    ctx.fillStyle = '#6FBDE6';
    ctx.beginPath(); ctx.moveTo(x, y - 6 * u); ctx.quadraticCurveTo(x + 4.6 * u, y + 1.5 * u, x, y + 3.2 * u); ctx.quadraticCurveTo(x - 4.6 * u, y + 1.5 * u, x, y - 6 * u); ctx.fill();
  }
}

const FACE_ARC = { around: 0.95, top: Math.PI / 2 - 0.78, bottom: Math.PI / 2 + 0.67 };

function buildFace(kit, rig, look, hair) {
  const canvas = document.createElement('canvas');
  canvas.width = 512;
  canvas.height = 384;
  drawFace(canvas.getContext('2d'), 512, 384, look.expression, look.face || {}, hair);
  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.anisotropy = 4;
  const material = new THREE.MeshBasicMaterial({ map: texture, transparent: true, depthWrite: false });
  const face = new THREE.Mesh(headPatch(HEAD.r + 0.004, FACE_ARC), material);
  face.renderOrder = 1;
  rig.head.add(face);
}

/** The nose is the one face shape that is real geometry, so it shows from the side. */
function buildNose(kit, rig, kind, skin) {
  const flesh = kit.mat(shade(skin, -0.035));
  const y = HEAD.y - 0.04;
  const z = HEAD.r * HEAD.scale[2];
  if (kind === 'round') kit.add(rig.head, ball(0.062, [1, 0.9, 0.9]), flesh, { p: [0, y, z + 0.012] });
  else if (kind === 'pointed') kit.add(rig.head, ball(1, [0.04, 0.05, 0.09]), flesh, { p: [0, y + 0.01, z + 0.02], r: [0.3, 0, 0] });
  else if (kind === 'wide') kit.add(rig.head, ball(1, [0.088, 0.046, 0.052]), flesh, { p: [0, y, z + 0.004] });
  else if (kind !== 'none') kit.add(rig.head, ball(0.036), flesh, { p: [0, y, z + 0.006] });
}

/* ---------- body ---------- */

function buildBody(kit, rig, skin) {
  const flesh = kit.mat(skin);
  kit.add(rig.spine, torsoShell(0, -0.1, 0.6, { closed: true }), flesh);
  kit.add(rig.spine, cyl(0.07, 0.078, 0.1), flesh, { p: [0, 0.62, 0], hull: false });
  kit.add(rig.head, inHead(ball(HEAD.r, [1, 1, 1], 36)), flesh);
  for (const side of [1, -1]) kit.add(rig.head, ball(0.07, [0.5, 1, 0.8]), flesh, { p: [side * 0.395, HEAD.y - 0.03, 0] });
  for (const arm of Object.values(rig.arms)) {
    kit.add(arm.upper, limb(DIM.arm, DIM.upper), flesh);
    kit.add(arm.fore, limb(DIM.arm - 0.004, DIM.fore), flesh);
    kit.add(arm.hand, ball(0.085 * Math.sqrt(DIM.arm / 0.07), [1, 1.05, 0.9]), flesh);
  }
  for (const leg of Object.values(rig.legs)) {
    kit.add(leg.thigh, limb(DIM.leg, DIM.thigh), flesh);
    kit.add(leg.shin, limb(DIM.leg - 0.006, DIM.shin - 0.02), flesh);
    kit.add(leg.foot, ball(1, [0.075, 0.042, 0.12]), flesh, { p: [0, -0.018, 0.04] });
  }
}

/* ---------- parts ---------- */

const sides = (rig, which) => Object.values(rig[which]);

function buildTop(kit, rig, [main, accent = main], params) {
  const off = 0.014;
  const patterned = params.pattern ? kit.mat(main, { map: patternTexture(params.pattern, main, accent) }) : kit.mat(main);
  const plain = params.pattern === 'number' ? kit.mat(main) : patterned;
  const trim = kit.mat(params.collar === 'polo' ? accent : shade(main, -0.09));
  kit.add(rig.spine, torsoShell(off, -0.075, 0.585), patterned);
  if (params.sleeve !== 'none') {
    for (const arm of sides(rig, 'arms')) {
      kit.add(arm.upper, limb(DIM.arm + 0.016, params.sleeve === 'short' ? 0.13 : DIM.upper), plain);
      if (params.sleeve === 'long') {
        kit.add(arm.fore, limb(DIM.arm + 0.012, DIM.fore - 0.025), plain);
        if (params.ribbed) kit.add(arm.fore, cyl(DIM.arm + 0.016, DIM.arm + 0.016, 0.04), trim, { p: [0, -DIM.fore + 0.02, 0], hull: false });
      }
    }
  }
  if (params.collar === 'polo' || params.collar === 'shirt') {
    const points = [[0.098, 0.578], [0.15, 0.556], [0.157, 0.572], [0.108, 0.614]].map(([r, y]) => new THREE.Vector2(r, y));
    const collar = new THREE.LatheGeometry(points, 24, 0.36, TAU - 0.72);
    collar.scale(1.06 * wide(), 1, 0.9 * deep());
    kit.add(rig.spine, collar, kit.mat(params.collar === 'polo' ? accent : main, { side: THREE.DoubleSide }), { hull: false });
  } else {
    kit.add(rig.spine, torus(0.097, 0.02), trim, { p: [0, 0.592, 0], r: [Math.PI / 2, 0, 0], hull: false });
  }
  if (params.collar === 'hood') kit.add(rig.spine, ball(0.17, [1.25, 0.72, 0.9]), kit.mat(main), { p: [0, 0.555, -0.165 * deep()] });
  const detail = kit.mat(params.collar === 'polo' ? accent : shade(accent, -0.04));
  for (let i = 0; i < (params.buttons || 0); i += 1) {
    const y = 0.5 - i * 0.125;
    kit.add(rig.spine, ball(0.014), detail, { p: [0, y, frontZ(y, 0, off) + 0.004], hull: false });
  }
  if (params.pocket && params.collar !== 'hood') {
    for (const side of params.pockets === 2 ? [1, -1] : [1]) {
      const z = frontZ(0.36, 0.105, off);
      kit.add(rig.spine, rbox(0.09, 0.082, 0.014), trim, { p: [side * 0.105, 0.36, z], r: [0, side * 0.4, 0], hull: false });
      if (params.badge) kit.add(rig.spine, rbox(0.034, 0.038, 0.016), kit.mat(accent), { p: [side * 0.105, 0.365, z + 0.006], r: [0, side * 0.4, 0], hull: false });
    }
  }
  if (params.collar === 'hood') kit.add(rig.spine, rbox(0.2, 0.09, 0.014), trim, { p: [0, 0.07, frontZ(0.07, 0, off)], hull: false });
  if (params.ribbed) kit.add(rig.spine, torsoShell(off + 0.005, -0.075, -0.03, { collar: false }), trim, { hull: false });
}

function buildOuter(kit, rig, [main, accent = main], params) {
  const off = 0.03;
  const yMin = { waist: -0.02, hip: -0.13, knee: -0.4 }[params.length] ?? -0.13;
  const gap = params.open ? 0.62 : 0;
  const cloth = kit.mat(main, { side: THREE.DoubleSide, gloss: params.collar === 'hood' && !params.zip });
  const trim = kit.mat(shade(main, -0.1));
  kit.add(rig.spine, torsoShell(off, yMin, 0.578, { gap, flare: params.length === 'waist' ? null : 0.09 }), cloth);
  if (params.sleeve === 'long') {
    for (const arm of sides(rig, 'arms')) {
      kit.add(arm.upper, limb(DIM.arm + 0.03, DIM.upper), cloth);
      kit.add(arm.fore, limb(DIM.arm + 0.026, DIM.fore - 0.015), cloth);
      if (params.ribbed) kit.add(arm.fore, cyl(DIM.arm + 0.03, DIM.arm + 0.03, 0.04), trim, { p: [0, -DIM.fore + 0.025, 0], hull: false });
    }
  }
  if (params.collar === 'stand') {
    const points = [[0.104, 0.572], [0.128, 0.576], [0.122, 0.635], [0.106, 0.632]].map(([r, y]) => new THREE.Vector2(r, y));
    const collar = new THREE.LatheGeometry(points, 24, gap / 2, TAU - gap);
    collar.scale(1.06 * wide(), 1, 0.92 * deep());
    kit.add(rig.spine, collar, kit.mat(accent, { side: THREE.DoubleSide }), { hull: false });
  } else if (params.collar === 'lapel') {
    for (const side of [1, -1]) kit.add(rig.spine, rbox(0.075, 0.21, 0.014), trim, { p: [side * 0.092, 0.44, frontZ(0.44, 0.092, off) + 0.006], r: [0, side * 0.42, side * 0.3], hull: false });
  } else if (params.collar === 'hood') {
    kit.add(rig.spine, ball(0.18, [1.25, 0.72, 0.9]), cloth, { p: [0, 0.56, -0.18 * deep()] });
  }
  if (params.reflective) for (const y of [0.15, 0.36]) kit.add(rig.spine, torsoShell(off + 0.004, y, y + 0.045, { collar: false }), kit.mat(accent, { gloss: true }), { hull: false });
  if (params.zip) kit.add(rig.spine, rbox(0.016, 0.578 - yMin - 0.04, 0.01), kit.mat(accent), { p: [0, (0.578 + yMin) / 2, frontZ(0.2, 0, off) + 0.002], hull: false });
  for (let i = 0; i < (params.buttons || 0); i += 1) {
    const y = 0.42 - i * 0.2;
    kit.add(rig.spine, ball(0.017), kit.mat(accent), { p: [0, y, frontZ(y, 0, off) + 0.004], hull: false });
  }
  if (params.pockets) for (const side of [1, -1]) kit.add(rig.spine, rbox(0.1, 0.085, 0.014), trim, { p: [side * 0.14, yMin + 0.13, frontZ(0.05, 0.14, off + (params.length === 'knee' ? 0.02 : 0))], r: [0, side * 0.5, 0], hull: false });
  if (params.ribbed) kit.add(rig.spine, torsoShell(off + 0.005, yMin, yMin + 0.045, { gap, flare: 0.09, collar: false }), trim, { hull: false });
}

function buildApron(kit, rig, [main, accent = main]) {
  const cloth = kit.mat(main, { side: THREE.DoubleSide });
  const tie = kit.mat(accent, { side: THREE.DoubleSide });
  kit.add(rig.spine, torsoShell(0.036, 0.14, 0.46, { arc: [-0.5, 1], collar: false }), cloth);
  kit.add(rig.spine, torsoShell(0.036, -0.36, 0.14, { arc: [-1.1, 2.2], flare: 0.06, collar: false }), cloth);
  kit.add(rig.spine, torsoShell(0.04, 0.12, 0.16, { collar: false }), tie, { hull: false });
  kit.add(rig.spine, torus(0.112, 0.012), tie, { p: [0, 0.56, 0.02], r: [Math.PI / 2 - 0.5, 0, 0], hull: false });
  kit.add(rig.spine, rbox(0.17, 0.09, 0.014), tie, { p: [0, -0.1, frontZ(0.03, 0, 0.05)], hull: false });
}

function buildBottom(kit, rig, [main, accent = main], params) {
  const off = 0.012;
  const cloth = params.pattern ? kit.mat(main, { map: patternTexture(params.pattern, main, accent), side: THREE.DoubleSide }) : kit.mat(main, { side: THREE.DoubleSide });
  if (params.kind === 'skirt' || params.kind === 'long-skirt') {
    const long = params.kind === 'long-skirt';
    const points = (long ? [[0.236, 0.09], [0.25, 0], [0.275, -0.25], [0.29, -0.5], [0.275, -0.505]] : [[0.236, 0.09], [0.262, 0], [0.33, -0.25], [0.315, -0.255]]).map(([r, y]) => new THREE.Vector2(r, y));
    const skirt = new THREE.LatheGeometry(points.reverse(), 36);
    skirt.scale(TORSO_X * (1 + BELLY), 1, 0.88 * deep() * (1 + BELLY));
    kit.add(rig.pelvis, skirt, cloth);
    kit.add(rig.pelvis, torsoShell(off + 0.012, 0.05, 0.1, { collar: false }), kit.mat(shade(main, -0.1)), { hull: false });
    return;
  }
  if (params.kind === 'mawashi') {
    const sash = kit.mat(accent, { side: THREE.DoubleSide });
    kit.add(rig.pelvis, torsoShell(0.014, -0.1, 0.02, { closed: true, collar: false }), cloth);
    kit.add(rig.pelvis, torsoShell(0.034, -0.02, 0.15, { collar: false }), cloth);
    kit.add(rig.pelvis, torsoShell(0.04, -0.3, -0.01, { arc: [-0.36, 0.72], flare: 0.02, collar: false }), sash);
    kit.add(rig.pelvis, ball(0.06, [1.3, 0.8, 0.7]), cloth, { p: [0, 0.08, -(torsoR(0.08) * TORSO_Z + 0.05)] });
    return;
  }
  const shorts = params.kind === 'shorts';
  kit.add(rig.pelvis, torsoShell(off, -0.1, 0.1, { closed: true, collar: false }), cloth);
  for (const leg of sides(rig, 'legs')) {
    kit.add(leg.thigh, limb(DIM.leg + 0.016, shorts ? 0.15 : DIM.thigh), cloth);
    if (!shorts) {
      kit.add(leg.shin, limb(DIM.leg + 0.01, DIM.shin - 0.04), cloth);
      if (params.cuffs) kit.add(leg.shin, cyl(DIM.leg + 0.016, DIM.leg + 0.016, 0.045), kit.mat(accent), { p: [0, -DIM.shin + 0.05, 0], hull: false });
      if (params.stripe) {
        kit.add(leg.thigh, rbox(0.014, DIM.thigh, 0.034), kit.mat(accent), { p: [leg.side * (DIM.leg + 0.014), -DIM.thigh / 2, 0], hull: false });
        kit.add(leg.shin, rbox(0.014, DIM.shin - 0.05, 0.034), kit.mat(accent), { p: [leg.side * (DIM.leg + 0.008), -(DIM.shin - 0.05) / 2, 0], hull: false });
      }
    }
    if (params.pockets) kit.add(leg.thigh, rbox(0.03, 0.105, 0.1), kit.mat(shade(main, -0.08)), { p: [leg.side * (DIM.leg + 0.012), -0.15, 0], hull: false });
  }
}

function buildShoes(kit, rig, [main, accent = main], params) {
  const kind = params.kind;
  const body = kit.mat(main, { gloss: kind === 'rainboot' || kind === 'loafer' });
  const sole = kit.mat(accent);
  for (const leg of sides(rig, 'legs')) {
    if (kind === 'sandal') {
      kit.add(leg.foot, rbox(0.16, 0.026, 0.27, 0.012), body, { p: [0, -0.047, 0.045] });
      kit.add(leg.foot, torus(0.078, 0.016, Math.PI), sole, { p: [0, -0.04, 0.075], hull: false });
      continue;
    }
    const size = kind === 'loafer' ? [0.084, 0.05, 0.138] : kind === 'sneaker' ? [0.088, 0.062, 0.14] : [0.093, 0.07, 0.146];
    kit.add(leg.foot, ball(1, size), body, { p: [0, -0.022, 0.05] });
    kit.add(leg.foot, ball(1, [size[0] + 0.006, 0.022, size[2] + 0.006]), sole, { p: [0, -0.038, 0.05] });
    if (kind === 'sneaker') kit.add(leg.foot, rbox(0.07, 0.014, 0.05), sole, { p: [0, 0.03, 0.075], r: [0.5, 0, 0], hull: false });
    if (kind === 'boot' || kind === 'rainboot') {
      const height = kind === 'boot' ? 0.14 : 0.2;
      kit.add(leg.shin, cyl(DIM.leg + 0.016, DIM.leg + 0.008, height), body, { p: [0, -DIM.shin + height / 2 - 0.01, 0] });
      kit.add(leg.shin, cyl(DIM.leg + 0.02, DIM.leg + 0.02, 0.03), kind === 'boot' ? kit.mat(shade(main, 0.08)) : sole, { p: [0, -DIM.shin + height - 0.02, 0], hull: false });
    }
  }
}

/** Returns true when the hat covers the top of the head (bulky hair is then left out). */
function buildHat(kit, rig, [main, accent = main], params) {
  const head = rig.head;
  const c = kit.mat(main, { gloss: params.kind === 'hardhat' });
  const a = kit.mat(accent);
  const dome = (r, to) => headPatch(r, { top: 0, bottom: to });
  const at = (y) => HEAD.y + y;
  switch (params.kind) {
    case 'cap':
      kit.add(head, dome(0.426, 1.2), c);
      kit.add(head, ball(1, [0.25, 0.022, 0.2]), a, { p: [0, at(0.15), 0.46], r: [0.04, 0, 0] });
      kit.add(head, ball(0.03), a, { p: [0, at(0.4), 0], hull: false });
      return true;
    case 'beanie':
      kit.add(head, dome(0.43, 1.34), c);
      kit.add(head, headPatch(0.447, { top: 1.06, bottom: 1.36 }), a);
      kit.add(head, ball(0.085), a, { p: [0, at(0.43), 0] });
      return true;
    case 'peci': {
      const g = cyl(0.3, 0.335, 0.27, false, 32);
      g.scale(0.96, 1, 1.08);
      kit.add(head, g, c, { p: [0, at(0.345), 0] });
      return true;
    }
    case 'caping':
      kit.add(head, new THREE.ConeGeometry(0.64, 0.34, 36), c, { p: [0, at(0.37), 0] });
      kit.add(head, torus(0.64, 0.014), a, { p: [0, at(0.2), 0], r: [Math.PI / 2, 0, 0], hull: false });
      return true;
    case 'hardhat':
      kit.add(head, dome(0.44, 1.24), c);
      kit.add(head, cyl(0.52, 0.52, 0.026, false, 36), c, { p: [0, at(0.13), 0.03] });
      kit.add(head, torus(0.44, 0.024, Math.PI), a, { p: [0, at(0), 0], r: [0, Math.PI / 2, 0], hull: false });
      return true;
    case 'beret':
      kit.add(head, ball(1, [0.42, 0.13, 0.42]), c, { p: [0.05, at(0.32), 0], r: [0, 0, -0.2] });
      kit.add(head, headPatch(0.42, { top: 1.08, bottom: 1.24 }), c, { hull: false });
      kit.add(head, cyl(0.045, 0.045, 0.012), a, { p: [-0.14, at(0.24), 0.37], r: [Math.PI / 2 - 0.5, 0, 0.3], hull: false });
      return true;
    case 'bucket': {
      kit.add(head, dome(0.427, 1.22), c);
      // The brim stops above the eyes: a hat must never hide the face it sits on.
      const brim = new THREE.LatheGeometry([[0.39, 0.17], [0.56, 0.085], [0.552, 0.072], [0.385, 0.152]].map(([r, y]) => new THREE.Vector2(r, y)), 36);
      kit.add(head, brim, kit.mat(main, { side: THREE.DoubleSide }), { p: [0, HEAD.y, 0] });
      kit.add(head, headPatch(0.433, { top: 1.08, bottom: 1.2 }), a, { hull: false });
      return true;
    }
    case 'straw':
      kit.add(head, cyl(0.31, 0.335, 0.2, false, 32), c, { p: [0, at(0.31), 0] });
      kit.add(head, cyl(0.68, 0.68, 0.022, false, 40), c, { p: [0, at(0.215), 0] });
      kit.add(head, cyl(0.34, 0.34, 0.055, true, 32), a, { p: [0, at(0.255), 0], hull: false });
      return true;
    case 'chef':
      kit.add(head, cyl(0.335, 0.345, 0.17, false, 32), c, { p: [0, at(0.29), 0] });
      kit.add(head, ball(1, [0.43, 0.2, 0.43]), c, { p: [0, at(0.5), 0] });
      return true;
    case 'headband':
      kit.add(head, headPatch(0.412, { top: 1.02, bottom: 1.2 }), c);
      kit.add(head, ball(0.045), a, { p: [0.08, at(0.17), -0.4], hull: false });
      kit.add(head, ball(0.045), a, { p: [-0.08, at(0.15), -0.4], hull: false });
      return false;
    case 'headphones':
      kit.add(head, torus(0.435, 0.026, Math.PI), c, { p: [0, at(0), 0] });
      for (const side of [1, -1]) {
        kit.add(head, cyl(0.125, 0.125, 0.08), c, { p: [side * 0.42, at(-0.03), 0], r: [0, 0, Math.PI / 2] });
        kit.add(head, cyl(0.09, 0.09, 0.09), a, { p: [side * 0.425, at(-0.03), 0], r: [0, 0, Math.PI / 2], hull: false });
      }
      return false;
    default:
      return false;
  }
}

function buildHair(kit, rig, color, params, covered) {
  const head = rig.head;
  const hair = kit.mat(color);
  const at = (y) => HEAD.y + y;
  const r = 0.413;
  // The cap of hair is tipped back so the hairline is high at the front, low at the nape.
  const cap = (to, tilt = 0.32) => { const g = new THREE.SphereGeometry(r, 28, 16, 0, TAU, 0, to); g.rotateX(-tilt); return inHead(g); };
  const curtain = (bottom, radius = 0.428) => headPatch(radius, { facing: Math.PI, around: 2.25, top: 0.95, bottom });
  const kind = params.kind;
  kit.add(head, cap(kind === 'bob' || kind === 'long' ? 1.3 : 1.2), hair);
  if (kind === 'side' && !covered) kit.add(head, ball(1, [0.24, 0.07, 0.13]), hair, { p: [0.1, at(0.27), 0.3], r: [0.5, 0, -0.25] });
  if (kind === 'bob') kit.add(head, curtain(2.0), hair);
  if (kind === 'long') {
    kit.add(head, curtain(2.15), hair);
    kit.add(head, ball(1, [0.36, 0.34, 0.13]), hair, { p: [0, at(-0.36), -0.27] });
  }
  if (kind === 'ponytail') {
    kit.add(head, ball(0.1), hair, { p: [0, at(0.14), -0.42] });
    kit.add(head, ball(1, [0.095, 0.22, 0.095]), hair, { p: [0, at(-0.06), -0.5], r: [0.25, 0, 0] });
  }
  if (kind === 'bun' && !covered) kit.add(head, ball(0.15), hair, { p: [0, at(0.4), -0.14] });
  if (kind === 'bun' && covered) kit.add(head, ball(0.12), hair, { p: [0, at(-0.02), -0.44] });
  if (kind === 'topknot' && !covered) {
    kit.add(head, ball(0.085), hair, { p: [0, at(0.42), -0.04] });
    kit.add(head, ball(1, [0.05, 0.04, 0.13]), hair, { p: [0, at(0.45), 0.07], r: [0.25, 0, 0] });
  }
  if (kind === 'curly') {
    const puff = (theta, phi, size) => kit.add(head, ball(size), hair, { p: [Math.sin(theta) * Math.sin(phi) * 0.4, at(Math.cos(theta) * 0.38), Math.sin(theta) * Math.cos(phi) * 0.38] });
    if (!covered) {
      for (let i = 0; i < 9; i += 1) puff(0.95, (i / 9) * TAU, 0.13);
      for (let i = 0; i < 5; i += 1) puff(0.4, (i / 5) * TAU + 0.3, 0.14);
    }
    for (let i = 0; i < 7; i += 1) puff(1.6, Math.PI + ((i - 3) / 3) * 1.55, 0.11);
  }
  if (kind === 'spiky' && !covered) {
    for (const [theta, phi] of [[0.25, 0], [0.7, 0.4], [0.7, -0.5], [0.75, 1.6], [0.75, -1.7], [0.8, 2.7], [0.8, -2.8], [1.05, 0]]) {
      const spike = new THREE.ConeGeometry(0.09, 0.24, 10);
      spike.translate(0, 0.1, 0);
      const mesh = kit.add(head, spike, hair, { p: [Math.sin(theta) * Math.sin(phi) * 0.38, at(Math.cos(theta) * 0.36), Math.sin(theta) * Math.cos(phi) * 0.37] });
      mesh.rotation.set(theta * Math.cos(phi), 0, -theta * Math.sin(phi));
    }
  }
}

function buildGlasses(kit, rig, [main], params) {
  const frame = kit.mat(main, { gloss: true });
  const square = params.kind === 'square';
  const y = HEAD.y + 0.02;
  for (const side of [1, -1]) {
    const ring = square ? new THREE.TorusGeometry(0.115, 0.016, 8, 4) : torus(0.098, 0.015);
    if (square) ring.rotateZ(Math.PI / 4);
    kit.add(rig.head, ring, frame, { p: [side * 0.152, y, 0.392], r: [0, side * 0.36, 0], hull: false });
    if (params.kind === 'shades') kit.add(rig.head, new THREE.CircleGeometry(0.095, 24), kit.mat(shade(main, 0.04), { gloss: true }), { p: [side * 0.152, y, 0.39], r: [0, side * 0.36, 0], hull: false });
    kit.add(rig.head, tube([[side * 0.245, y, 0.36], [side * 0.36, y, 0.2], [side * 0.395, y - 0.01, 0.02]], 0.011), frame, { hull: false });
  }
  kit.add(rig.head, tube([[-0.06, y + 0.015, 0.41], [0, y + 0.03, 0.422], [0.06, y + 0.015, 0.41]], 0.012, 8), frame, { hull: false });
}

function buildMask(kit, rig, [main, accent = main], params) {
  const cloth = kit.mat(main, { side: THREE.DoubleSide });
  if (params.kind === 'bandana') {
    kit.add(rig.head, headPatch(0.42, { around: 1.5, top: Math.PI / 2 + 0.06, bottom: Math.PI / 2 + 0.78 }), cloth);
    kit.add(rig.head, headPatch(0.421, { facing: Math.PI, around: 1.7, top: Math.PI / 2 + 0.06, bottom: Math.PI / 2 + 0.2 }), cloth, { hull: false });
    kit.add(rig.head, ball(0.05), kit.mat(accent), { p: [0, HEAD.y - 0.06, -0.41], hull: false });
    return;
  }
  kit.add(rig.head, headPatch(0.418, { around: 0.66, top: Math.PI / 2 + 0.1, bottom: Math.PI / 2 + 0.66 }), cloth);
  const strap = kit.mat(accent);
  for (const side of [1, -1]) {
    for (const dy of [-0.05, -0.2]) kit.add(rig.head, tube([[side * 0.25, HEAD.y + dy, 0.34], [side * 0.37, HEAD.y + dy * 0.7 - 0.02, 0.17], [side * 0.4, HEAD.y - 0.06, 0.02]], 0.007), strap, { hull: false });
  }
}

function buildNeck(kit, rig, [main, accent = main], params, lift) {
  const spine = rig.spine;
  const c = kit.mat(main);
  const a = kit.mat(accent);
  const front = (y, x = 0) => frontZ(y, x, lift) + 0.012;
  switch (params.kind) {
    case 'scarf': {
      const wrap = torus(0.125, 0.052);
      wrap.scale(1.15 * wide(), 1.1, 0.75 * deep());
      kit.add(spine, wrap, c, { p: [0, 0.6, 0], r: [Math.PI / 2, 0, 0] });
      kit.add(spine, rbox(0.1, 0.24, 0.035), c, { p: [0.085, 0.45, front(0.45, 0.085) + 0.014], r: [0, 0.3, -0.1] });
      kit.add(spine, rbox(0.104, 0.04, 0.039), a, { p: [0.096, 0.36, front(0.36, 0.096) + 0.014], r: [0, 0.3, -0.1], hull: false });
      break;
    }
    case 'tie':
      kit.add(spine, rbox(0.05, 0.045, 0.03), c, { p: [0, 0.555, front(0.555) + 0.004], hull: false });
      kit.add(spine, plate([[-0.02, 0], [0.02, 0], [0.04, -0.2], [0, -0.26], [-0.04, -0.2]], 0.012), c, { p: [0, 0.54, front(0.4) + 0.002], r: [0.06, 0, 0], hull: false });
      kit.add(spine, plate([[-0.025, -0.07], [0.025, -0.06], [0.03, -0.085], [-0.03, -0.095]], 0.014), a, { p: [0, 0.54, front(0.4) + 0.003], r: [0.06, 0, 0], hull: false });
      break;
    case 'bow':
      for (const side of [1, -1]) kit.add(spine, ball(1, [0.058, 0.036, 0.022]), c, { p: [side * 0.055, 0.558, front(0.558) + 0.006], r: [0, 0, side * 0.25], hull: false });
      kit.add(spine, ball(0.022), a, { p: [0, 0.558, front(0.558) + 0.012], hull: false });
      break;
    case 'lanyard':
    case 'whistle': {
      const drop = params.kind === 'lanyard' ? 0.27 : 0.4;
      for (const side of [1, -1]) kit.add(spine, tube([[side * 0.1, 0.6, 0.02], [side * 0.085, 0.5, front(0.5, 0.085)], [0, drop, front(drop)]], 0.009), c, { hull: false });
      if (params.kind === 'lanyard') {
        kit.add(spine, rbox(0.09, 0.115, 0.012), a, { p: [0, drop - 0.07, front(drop - 0.07) + 0.004], hull: false });
        kit.add(spine, rbox(0.05, 0.03, 0.014), c, { p: [0, drop - 0.045, front(drop - 0.045) + 0.01], hull: false });
      } else {
        kit.add(spine, cyl(0.024, 0.024, 0.06), a, { p: [0.01, drop - 0.03, front(drop - 0.03) + 0.016], r: [0, 0, Math.PI / 2], hull: false });
        kit.add(spine, rbox(0.04, 0.018, 0.03), a, { p: [0.05, drop - 0.03, front(drop - 0.03) + 0.016], hull: false });
      }
      break;
    }
    case 'stethoscope': {
      for (const side of [1, -1]) kit.add(spine, tube([[side * 0.1, 0.61, -0.02], [side * 0.125, 0.56, 0.08], [side * 0.11, 0.42, front(0.42, 0.11)], [side * 0.07, 0.3, front(0.3, 0.07)]], 0.012), c, { hull: false });
      kit.add(spine, tube([[-0.07, 0.3, front(0.3, 0.07)], [0, 0.26, front(0.26)], [0.07, 0.3, front(0.3, 0.07)]], 0.012, 10), c, { hull: false });
      kit.add(spine, cyl(0.036, 0.036, 0.02), a, { p: [0, 0.24, front(0.24) + 0.008], r: [Math.PI / 2, 0, 0], hull: false });
      break;
    }
    default:
  }
}

function buildBag(kit, rig, [main, accent = main], params, lift) {
  const spine = rig.spine;
  const c = kit.mat(main);
  const a = kit.mat(accent);
  const back = (y) => -(torsoR(y) * TORSO_Z + lift);
  const straps = (width, low) => {
    for (const side of [1, -1]) {
      kit.add(spine, tube([[side * width, 0.5, back(0.5) - 0.02], [side * (width + 0.03), 0.6, -0.02], [side * (width + 0.04), 0.5, frontZ(0.5, width + 0.04, lift) + 0.012], [side * (width + 0.05), 0.3, frontZ(0.3, width + 0.05, lift) + 0.012], [side * (width + 0.05), low, 0.02]], 0.02, 24), kit.mat(shade(main, -0.14)), { hull: false });
    }
  };
  switch (params.kind) {
    case 'backpack':
      kit.add(spine, rbox(0.32, 0.38, 0.16, 0.05), c, { p: [0, 0.3, back(0.3) - 0.07] });
      kit.add(spine, rbox(0.22, 0.15, 0.05, 0.02), a, { p: [0, 0.22, back(0.3) - 0.155] });
      straps(0.1, 0.14);
      break;
    case 'delivery':
      kit.add(spine, rbox(0.44, 0.42, 0.28, 0.03), c, { p: [0, 0.34, back(0.3) - 0.14] });
      kit.add(spine, rbox(0.3, 0.26, 0.012, 0.004), a, { p: [0, 0.36, back(0.3) - 0.283], hull: false });
      straps(0.11, 0.16);
      break;
    case 'sling': {
      const strap = torus(0.262 + lift, 0.014, TAU, 40);
      strap.rotateX(Math.PI / 2);
      strap.scale(TORSO_X, 1, TORSO_Z + 0.04);
      kit.add(spine, strap, a, { p: [0, 0.3, 0], r: [0, 0, -0.85], hull: false });
      kit.add(spine, rbox(0.17, 0.125, 0.075, 0.025), c, { p: [0.2, 0.06, 0.15 + lift], r: [0, 0.6, 0] });
      kit.add(spine, rbox(0.1, 0.03, 0.08, 0.01), a, { p: [0.2, 0.1, 0.155 + lift], r: [0, 0.6, 0], hull: false });
      break;
    }
    case 'waist':
      kit.add(spine, torsoShell(lift + 0.006, 0.03, 0.075, { collar: false }), a, { hull: false });
      kit.add(spine, rbox(0.19, 0.095, 0.08, 0.03), c, { p: [0.03, 0.05, frontZ(0.05, 0.03, lift) + 0.03] });
      kit.add(spine, rbox(0.12, 0.014, 0.084, 0.005), a, { p: [0.03, 0.075, frontZ(0.05, 0.03, lift) + 0.03], hull: false });
      break;
    default:
  }
}

const METAL = '#9AA3AD';

function buildProp(kit, rig, [main, accent = main], params) {
  const grip = rig.grip;
  const c = kit.mat(main);
  const a = kit.mat(accent);
  // Tall things lean away from the head; a hook keeps their top above it whatever the pose.
  const lean = new THREE.Group();
  lean.rotation.z = 0.16;
  grip.add(lean);
  switch (params.kind) {
    case 'umbrella': {
      const shaft = kit.add(lean, cyl(0.012, 0.012, 1), a, { hull: false });
      const top = new THREE.Group();
      lean.add(top);
      const canopy = new THREE.SphereGeometry(0.56, 10, 6, 0, TAU, 0, 1.15);
      canopy.scale(1, 0.62, 1);
      kit.add(top, canopy, kit.mat(main, { side: THREE.DoubleSide }), { p: [0, -0.2, 0] });
      kit.add(top, cyl(0.004, 0.014, 0.08), a, { p: [0, 0.18, 0], hull: false });
      kit.add(lean, torus(0.035, 0.012, Math.PI), a, { p: [0.035, -0.1, 0], r: [0, 0, Math.PI], hull: false });
      kit.hooks.push((hand) => {
        // Long enough to clear the head, and tipped towards it so the canopy covers the figure.
        const reach = Math.max(0.5, 2.34 - hand.y);
        lean.rotation.z = -Math.atan2(Math.abs(hand.x) * 0.62, reach);
        top.position.y = reach;
        shaft.scale.y = reach + 0.1;
        shaft.position.y = (reach - 0.1) / 2;
      });
      break;
    }
    case 'balloon': {
      const top = new THREE.Group();
      lean.add(top);
      kit.add(top, ball(1, [0.22, 0.26, 0.22]), kit.mat(main, { gloss: true }));
      kit.add(top, new THREE.ConeGeometry(0.03, 0.05, 10), c, { p: [0, -0.27, 0], hull: false });
      const string = kit.add(lean, cyl(0.004, 0.004, 1), a, { hull: false });
      kit.hooks.push((hand) => {
        const reach = Math.max(0.6, 2.45 - hand.y);
        top.position.y = reach;
        string.scale.y = reach - 0.28;
        string.position.y = (reach - 0.28) / 2;
      });
      break;
    }
    case 'hoe':
      kit.add(lean, cyl(0.015, 0.015, 1.25), c, { p: [0, 0.12, 0] });
      kit.add(lean, rbox(0.15, 0.012, 0.12, 0.004), a, { p: [0, 0.74, 0.06], r: [0.35, 0, 0] });
      break;
    case 'phone':
      kit.add(grip, rbox(0.085, 0.165, 0.016, 0.006), c, { p: [0, 0.07, 0.03], r: [-0.25, 0, 0] });
      kit.add(grip, rbox(0.072, 0.145, 0.004, 0.001), kit.mat(accent, { gloss: true }), { p: [0, 0.072, 0.02], r: [-0.25, 0, 0], hull: false });
      break;
    case 'book':
      kit.add(grip, rbox(0.17, 0.22, 0.045, 0.008), c, { p: [0, 0.08, 0.05], r: [-0.12, 0.2, 0] });
      kit.add(grip, rbox(0.155, 0.205, 0.036, 0.004), a, { p: [0.012, 0.08, 0.05], r: [-0.12, 0.2, 0], hull: false });
      kit.add(grip, rbox(0.1, 0.03, 0.006, 0.001), a, { p: [0, 0.14, 0.076], r: [-0.12, 0.2, 0], hull: false });
      break;
    case 'mug':
      kit.add(grip, cyl(0.062, 0.055, 0.11), c, { p: [0, 0.04, 0.06] });
      kit.add(grip, torus(0.036, 0.012), c, { p: [-0.066, 0.04, 0.06] });
      kit.add(grip, cyl(0.054, 0.054, 0.006), kit.mat('#5A3A22'), { p: [0, 0.094, 0.06], hull: false });
      kit.add(grip, cyl(0.064, 0.064, 0.02, true), a, { p: [0, 0.05, 0.06], hull: false });
      break;
    case 'wrench': {
      const head = new THREE.TorusGeometry(0.045, 0.017, 8, 20, 4.6);
      head.rotateZ(Math.PI / 2 + 0.85);
      kit.add(grip, rbox(0.034, 0.26, 0.018, 0.006), c, { p: [0, 0.1, 0.02] });
      kit.add(grip, head, c, { p: [0, 0.265, 0.02] });
      kit.add(grip, torus(0.026, 0.012), a, { p: [0, -0.045, 0.02] });
      break;
    }
    case 'brush':
      kit.add(grip, cyl(0.011, 0.014, 0.26), c, { p: [0, 0.08, 0.02] });
      kit.add(grip, cyl(0.02, 0.014, 0.05), kit.mat(METAL), { p: [0, 0.235, 0.02], hull: false });
      kit.add(grip, ball(1, [0.024, 0.055, 0.02]), a, { p: [0, 0.3, 0.02] });
      break;
    case 'parcel':
      kit.add(grip, rbox(0.24, 0.2, 0.22, 0.012), c, { p: [0.03, 0.06, 0.13] });
      kit.add(grip, rbox(0.05, 0.204, 0.224, 0.004), a, { p: [0.03, 0.06, 0.13], hull: false });
      kit.add(grip, rbox(0.1, 0.07, 0.004, 0.001), a, { p: [0.09, 0.06, 0.242], hull: false });
      break;
    case 'flashlight':
      kit.add(grip, cyl(0.03, 0.03, 0.17), c, { p: [0, 0.01, 0.07], r: [Math.PI / 2, 0, 0] });
      kit.add(grip, cyl(0.05, 0.032, 0.06), c, { p: [0, 0.01, 0.18], r: [Math.PI / 2, 0, 0] });
      kit.add(grip, cyl(0.042, 0.042, 0.008), kit.mat(accent, { gloss: true }), { p: [0, 0.01, 0.212], r: [Math.PI / 2, 0, 0], hull: false });
      break;
    case 'clipboard':
      kit.add(grip, rbox(0.19, 0.255, 0.016, 0.006), c, { p: [0, 0.09, 0.05], r: [-0.22, 0.25, 0] });
      kit.add(grip, rbox(0.16, 0.2, 0.004, 0.001), a, { p: [0, 0.082, 0.062], r: [-0.22, 0.25, 0], hull: false });
      kit.add(grip, rbox(0.07, 0.028, 0.016, 0.004), kit.mat(METAL), { p: [0, 0.2, 0.04], r: [-0.22, 0.25, 0], hull: false });
      break;
    case 'spatula':
      kit.add(grip, cyl(0.013, 0.013, 0.24), a, { p: [0, 0.08, 0.02] });
      kit.add(grip, rbox(0.085, 0.11, 0.008, 0.002), c, { p: [0, 0.25, 0.02] });
      break;
    default:
  }
}

/* ---------- models ---------- */

/** One primitive of a shape recipe, sized to fill its box. */
function pieceGeometry(piece) {
  const [x, y, z] = piece.size;
  switch (piece.shape) {
    case 'box':
      return rbox(x, y, z, Math.max(0.004, piece.round || Math.min(x, y, z) * 0.04));
    case 'cylinder': { const g = new THREE.CylinderGeometry(0.5, 0.5, 1, 28); g.scale(x, y, z); return g; }
    case 'cone': { const g = new THREE.ConeGeometry(0.5, 1, 28); g.scale(x, y, z); return g; }
    case 'capsule': {
      const r = Math.min(x, z) / 2;
      const g = new THREE.CapsuleGeometry(r, Math.max(0.001, y - 2 * r), 6, 18);
      g.scale(x / (2 * r), 1, z / (2 * r));
      return g;
    }
    case 'torus': {
      const tube = Math.min(z, x / 2 - 0.001) / 2;
      const g = new THREE.TorusGeometry(Math.max(0.001, x / 2 - tube), tube, 10, 32);
      g.scale(1, y / x, 1);
      return g;
    }
    default: { const g = new THREE.SphereGeometry(0.5, 24, 16); g.scale(x, y, z); return g; }
  }
}

function addPieces(kit, parent, model) {
  const palette = model.palette?.length ? model.palette : ['#9AA3AD'];
  for (const piece of model.pieces || []) {
    if (!Array.isArray(piece.size) || piece.size.some((value) => !(value > 0))) continue;
    const turn = (piece.turn || [0, 0, 0]).map((value) => value * DEG);
    kit.add(parent, pieceGeometry(piece), kit.mat(palette[piece.color] || palette[0]), { p: piece.at || [0, 0, 0], r: turn });
  }
}

function disposeTree(root, kit) {
  root.traverse((node) => {
    if (!node.isMesh) return;
    node.geometry.dispose();
    if (!node.userData.hull) { node.material.map?.dispose(); node.material.dispose(); }
  });
  kit.hull?.dispose();
}

/**
 * Builds an asset's 3D shape from its recipe (a palette and a list of pieces). The
 * result has the same interface as a figure, so the stage treats both alike.
 */
export function buildModel(model, style = {}) {
  const kit = new Kit({ material: 'cloth', outline: 'none', ...style });
  const root = new THREE.Group();
  addPieces(kit, root, model);
  const bounds = new THREE.Box3().setFromObject(root);
  if (bounds.isEmpty()) bounds.set(new THREE.Vector3(-0.5, 0, -0.5), new THREE.Vector3(0.5, 1, 0.5));
  return { root, bounds, pose() {}, dispose: () => disposeTree(root, kit) };
}

/** Puts an item asset's model in a hand, on the back or on the head of a figure. */
function attachModel(kit, rig, { slot, model, scale = 1, hangs = false }) {
  const holder = new THREE.Group();
  addPieces(kit, holder, model);
  const box = new THREE.Box3().setFromObject(holder);
  if (box.isEmpty()) return;
  const size = box.getSize(new THREE.Vector3());
  // Anything carried is brought down to a size a figure could hold.
  const fit = Math.min(1, 0.7 / Math.max(size.x, size.y, size.z)) * scale;
  const centre = box.getCenter(new THREE.Vector3());
  holder.scale.setScalar(fit);
  if (slot === 'back') {
    holder.position.set(-centre.x * fit, 0.3 - centre.y * fit, -(torsoR(0.3) * TORSO_Z + 0.05 + (size.z * fit) / 2) - centre.z * fit);
    rig.spine.add(holder);
  } else if (slot === 'head') {
    holder.position.set(-centre.x * fit, HEAD.y + HEAD.r * 0.9 - box.min.y * fit, -centre.z * fit);
    rig.head.add(holder);
  } else {
    // In a hand: a bag hangs from it, anything else is held by its middle.
    const y = hangs ? -box.max.y * fit + 0.03 : -centre.y * fit;
    holder.position.set(-centre.x * fit, y, -centre.z * fit + (hangs ? 0 : 0.06));
    (slot === 'left-hand' ? rig.gripL : rig.grip).add(holder);
  }
}

/**
 * A burial shroud (kain kafan): one wrap from the crown to past the feet, gathered and
 * tied above the head, with ties at the neck, the middle and the ankles. Arms and legs
 * are inside it, so they are not drawn: a figure in a shroud can only hop.
 */
function buildShroud(kit, rig, [main, accent = main]) {
  const cloth = kit.mat(main, { side: THREE.DoubleSide });
  const tie = kit.mat(accent);
  const profile = [[0.02, -0.64], [0.13, -0.62], [0.185, -0.5], [0.235, -0.2], [0.27, 0.1], [0.3, 0.38], [0.275, 0.52], [0.18, 0.61]];
  const wrap = new THREE.LatheGeometry(profile.map(([r, y]) => new THREE.Vector2(r, y)), 36);
  wrap.scale(1.08 * (1 + BELLY), 1, 0.84 * (1 + BELLY));
  kit.add(rig.spine, wrap, cloth);
  const band = (y, radius) => {
    const ring = torus(radius, 0.017);
    ring.rotateX(Math.PI / 2);
    ring.scale(1.08 * (1 + BELLY), 1, 0.84 * (1 + BELLY));
    kit.add(rig.spine, ring, tie, { p: [0, y, 0], hull: false });
  };
  band(0.59, 0.195);
  band(0.1, 0.275);
  band(-0.5, 0.19);

  // The hood: closed at the back, over the forehead and under the chin, open on the face.
  const r = HEAD.r * 1.07;
  const open = 0.86;
  const pieces = [
    new THREE.SphereGeometry(r, 28, 20, Math.PI / 2 + open, TAU - 2 * open),
    new THREE.SphereGeometry(r, 28, 8, 0, TAU, 0, 0.74),
    new THREE.SphereGeometry(r, 28, 8, 0, TAU, 2.36, Math.PI - 2.36),
  ];
  for (const piece of pieces) { piece.scale(...HEAD.scale); kit.add(rig.head, piece, cloth, { p: [0, HEAD.y, 0] }); }
  const crown = HEAD.y + r * HEAD.scale[1];
  const tuft = new THREE.ConeGeometry(0.11, 0.2, 14, 1, true);
  tuft.rotateX(Math.PI);
  kit.add(rig.head, tuft, cloth, { p: [0, crown + 0.1, 0] });
  const knot = torus(0.04, 0.016);
  knot.rotateX(Math.PI / 2);
  kit.add(rig.head, knot, tie, { p: [0, crown + 0.015, 0], hull: false });

  for (const key of ['L', 'R']) { rig.arms[key].upper.visible = false; rig.legs[key].thigh.visible = false; }
}

const BUILDERS = { top: buildTop, outer: buildOuter, apron: buildApron, shroud: buildShroud, bottom: buildBottom, shoes: buildShoes, glasses: buildGlasses, mask: buildMask };

/* ---------- assembly ---------- */

/**
 * Builds a figure for `look`. `style`: { material: 'cloth' | 'clay' | 'vinyl' | 'toon' | 'paper',
 * outline: 'sticker' | 'parts' | 'none', ghost: true for a plain mannequin (part thumbnails),
 * held: [{ slot, model, scale, hangs }] for item assets attached to the character }.
 */
export function buildFigure(look, catalog, style = {}) {
  const kit = new Kit({ material: 'cloth', outline: 'none', ghost: false, ...style });
  const limits = shapeBody(kit.style.ghost ? 0 : look.build);
  const rig = createRig();
  rig.limits = limits;
  const part = (id) => catalog.parts.find((entry) => entry.id === id);
  const worn = (slot) => {
    const entry = look.wear?.[slot];
    const def = entry && part(entry.part);
    return def ? { def, colors: def.colors.map((color, i) => entry.colors?.[i] || color) } : null;
  };

  const skin = kit.style.ghost ? GHOST : look.skin || '#EDC29B';
  const hairColor = look.hair?.colors?.[0] || catalog.hair_colors[0];
  buildBody(kit, rig, skin);
  if (!kit.style.ghost) {
    buildFace(kit, rig, look, hairColor);
    // A mask sits where the nose is, so the nose is left out under one.
    if (!look.wear?.mask) buildNose(kit, rig, look.face?.nose || 'button', skin);
  }

  for (const slot of ['bottom', 'top', 'outer', 'shoes', 'glasses', 'mask']) {
    const item = worn(slot);
    if (item) BUILDERS[item.def.shape]?.(kit, rig, item.colors, item.def.params || {});
  }
  const outer = worn('outer');
  // Things worn over the chest sit outside whatever is underneath.
  const lift = outer ? 0.034 : worn('top') ? 0.016 : 0.002;
  const neck = worn('neck');
  if (neck) buildNeck(kit, rig, neck.colors, neck.def.params, outer && !outer.def.params.open ? lift : Math.min(lift, 0.016));
  const bag = worn('bag');
  if (bag) buildBag(kit, rig, bag.colors, bag.def.params, lift);
  const hat = worn('hat');
  const covered = hat ? buildHat(kit, rig, hat.colors, hat.def.params) : false;
  const hair = look.hair && catalog.hair.find((entry) => entry.id === look.hair.part);
  // A shroud covers the whole head but the face, so no hair shows under it.
  if (hair && worn('outer')?.def.shape !== 'shroud') buildHair(kit, rig, hairColor, hair.params, covered);
  const prop = worn('prop');
  if (prop) buildProp(kit, rig, prop.colors, prop.def.params);
  for (const held of kit.style.held || []) attachModel(kit, rig, held);

  const handAt = new THREE.Vector3();
  return {
    root: rig.root,
    /** Sets every joint from a pose (see `poseOf`, `mixPose`, `movePose`). */
    pose(pose) {
      applyPose(rig, pose);
      if (kit.hooks.length) {
        const hand = rig.root.worldToLocal(rig.arms.R.hand.getWorldPosition(handAt));
        for (const hook of kit.hooks) hook(hand);
      }
    },
    dispose: () => disposeTree(rig.root, kit),
  };
}
