// The world a film plays in: a sky that fades to the horizon, haze, a sun or moon that
// casts shadows, ground or water, and the set dressing and weather a shot asks for.
// Everything here is a pure function of the film time, so a frame looks the same
// whether it is played, sought or encoded.

import * as THREE from '../vendor/three/three.module.js';

const TAU = Math.PI * 2;
/** A fixed pseudo-random number in 0..1: the same film always gets the same trees. */
const rand = (index, salt = 0) => { const x = Math.sin(index * 127.1 + salt * 311.7 + 13.37) * 43758.5453; return x - Math.floor(x); };
const span = (index, salt, low, high) => low + rand(index, salt) * (high - low);
const wrap = (value, low, high) => low + ((((value - low) % (high - low)) + (high - low)) % (high - low));

const DAY_LIGHT = { color: '#FFF6E0', power: 2.6, at: [9, 16, 9] };
// `haze` is where the air starts to hide things and where it hides them completely.
// `sky` is the light from above, the light bounced from below, and how strong they are.
export const BACKDROPS = {
  day: { top: '#3F8FDD', horizon: '#CFE8F6', ground: '#7DB85C', haze: [30, 150], sun: DAY_LIGHT, sky: ['#DCEBFF', '#7C9A5E', 1.5], orb: 14 },
  field: { top: '#4A9BE4', horizon: '#D9EEF7', ground: '#86C25E', haze: [30, 150], sun: DAY_LIGHT, sky: ['#DCEBFF', '#7C9A5E', 1.5], orb: 14 },
  dusk: { top: '#35477D', horizon: '#F6AE78', ground: '#9A8058', haze: [22, 120], sun: { color: '#FFB877', power: 2.3, at: [14, 6, 5] }, sky: ['#F2C7A8', '#6B5544', 1.2], orb: 6 },
  night: { top: '#070B1C', horizon: '#2C3B66', ground: '#6E8F68', haze: [18, 95], sun: { color: '#BCCDFF', power: 2.2, at: [-9, 15, 7] }, sky: ['#8094CC', '#2A3550', 1.55], orb: 14 },
  sea: { top: '#3A8BD8', horizon: '#CBE7F5', water: '#2A86BB', haze: [30, 140], sun: DAY_LIGHT, sky: ['#DCEBFF', '#5C8FAE', 1.5], orb: 14 },
  sky: { top: '#2F7FD6', horizon: '#BFE2F7', haze: [40, 220], sun: DAY_LIGHT, sky: ['#E6F2FF', '#A9CBE6', 1.7], orb: 14 },
  arena: { top: '#20242F', horizon: '#3A4152', arena: true, haze: null, sun: { color: '#FFFFFF', power: 2.3, at: [4, 14, 8] }, sky: ['#FFFFFF', '#3F9160', 1.5], orb: 14 },
  stage: { top: '#090B14', horizon: '#1B2034', ground: '#2A2D38', concert: true, haze: [18, 80], sun: { color: '#C9D4FF', power: 1.8, at: [-6, 13, 8] }, sky: ['#8E9AD0', '#20222E', 1.35], orb: 14 },
  indoor: { top: '#EFE5CF', horizon: '#EFE5CF', floor: '#C69F70', wall: '#EFE5CF', haze: null, sun: { color: '#FFF3DF', power: 2.0, at: [6, 12, 10] }, sky: ['#FFF7EA', '#B79A78', 1.6], orb: 14 },
};

const GEO = {
  ball: new THREE.SphereGeometry(1, 20, 14),
  rock: new THREE.DodecahedronGeometry(1, 0),
  leaf: new THREE.IcosahedronGeometry(1, 1),
  peak: new THREE.ConeGeometry(1, 1, 6),
  roof: new THREE.ConeGeometry(1, 1, 4),
  blade: new THREE.ConeGeometry(1, 1, 3),
  tube: new THREE.CylinderGeometry(1, 1, 1, 10),
  box: new THREE.BoxGeometry(1, 1, 1),
};
const paint = (color, extra = {}) => new THREE.MeshStandardMaterial({ color, roughness: 1, ...extra });
const glow = (color, extra = {}) => new THREE.MeshBasicMaterial({ color, fog: false, ...extra });

function part(parent, geometry, material, [x, y, z], [sx, sy, sz], shadow = true) {
  const mesh = new THREE.Mesh(geometry, material);
  mesh.position.set(x, y, z);
  mesh.scale.set(sx, sy, sz);
  mesh.castShadow = shadow;
  mesh.receiveShadow = shadow;
  parent.add(mesh);
  return mesh;
}

/** A tileable texture of soft light and dark patches, so flat ground does not look painted on. */
function mottled(seed, repeat) {
  const size = 256;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = size;
  const pen = canvas.getContext('2d');
  pen.fillStyle = '#e4e4e4';
  pen.fillRect(0, 0, size, size);
  for (let i = 0; i < 200; i += 1) {
    const x = rand(i, seed) * size;
    const y = rand(i, seed + 1) * size;
    const radius = 5 + rand(i, seed + 2) * 24;
    pen.fillStyle = rand(i, seed + 3) > 0.5 ? 'rgba(255,255,255,0.1)' : 'rgba(110,110,110,0.07)';
    // Each patch is drawn on every side as well, so the texture repeats without a seam.
    for (const dx of [-size, 0, size]) for (const dy of [-size, 0, size]) { pen.beginPath(); pen.arc(x + dx, y + dy, radius, 0, TAU); pen.fill(); }
  }
  const texture = new THREE.CanvasTexture(canvas);
  texture.wrapS = texture.wrapT = THREE.RepeatWrapping;
  texture.repeat.set(repeat, repeat);
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.anisotropy = 4;
  return texture;
}

let softDot = null;
/** A white dot that fades out at its edge: one particle, one wisp of mist. */
function dot() {
  if (softDot) return softDot;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 64;
  const pen = canvas.getContext('2d');
  const fade = pen.createRadialGradient(32, 32, 0, 32, 32, 32);
  fade.addColorStop(0, 'rgba(255,255,255,1)');
  fade.addColorStop(0.45, 'rgba(255,255,255,0.55)');
  fade.addColorStop(1, 'rgba(255,255,255,0)');
  pen.fillStyle = fade;
  pen.fillRect(0, 0, 64, 64);
  softDot = new THREE.CanvasTexture(canvas);
  softDot.colorSpace = THREE.SRGBColorSpace;
  return softDot;
}

/* ---------- set dressing ---------- */
// Each builder returns { group, animate?(time) }. The middle of the stage (|x| < 2.5
// near the front) is left clear: that is where the cast acts.

const side = (index, salt, near, far) => (index % 2 ? 1 : -1) * span(index, salt, near, far);

const SCENERY = {
  hills() {
    const group = new THREE.Group();
    const greens = [paint('#6FA65A'), paint('#82B56C')];
    for (let i = 0; i < 7; i += 1) part(group, GEO.ball, greens[i % 2], [-48 + i * 16 + span(i, 1, -4, 4), -1, span(i, 2, -52, -30)], [span(i, 3, 10, 17), span(i, 4, 3, 6.5), span(i, 5, 7, 11)], false);
    return { group };
  },
  mountains() {
    const group = new THREE.Group();
    const rock = paint('#73869B', { flatShading: true });
    const snow = paint('#F3F6FA', { flatShading: true });
    for (let i = 0; i < 6; i += 1) {
      const [x, z, height, radius] = [-60 + i * 24 + span(i, 1, -6, 6), span(i, 2, -88, -72), span(i, 3, 16, 28), span(i, 4, 12, 18)];
      part(group, GEO.peak, rock, [x, height / 2 - 0.5, z], [radius, height, radius], false);
      part(group, GEO.peak, snow, [x, height * 0.86 - 0.48, z], [radius * 0.29, height * 0.28, radius * 0.29], false);
    }
    return { group };
  },
  trees() {
    const group = new THREE.Group();
    const trunk = paint('#7A5536');
    const leaves = ['#3E8E4A', '#4FA55B', '#357F45'].map((color) => paint(color, { flatShading: true }));
    const crowns = [];
    for (let i = 0; i < 10; i += 1) {
      const tree = new THREE.Group();
      tree.position.set(side(i, 1, 5.5, 15), 0, span(i, 2, -15, -2.5));
      tree.scale.setScalar(span(i, 3, 0.8, 1.25));
      part(tree, GEO.tube, trunk, [0, 1, 0], [0.2, 2, 0.2]);
      const crown = new THREE.Group();
      crown.position.y = 2;
      part(crown, GEO.leaf, leaves[i % 3], [0, 1, 0], [1.5, 1.3, 1.5]);
      part(crown, GEO.leaf, leaves[(i + 1) % 3], [0.6, 1.9, 0.2], [1, 0.9, 1]);
      part(crown, GEO.leaf, leaves[(i + 2) % 3], [-0.5, 2.1, -0.2], [1.1, 1, 1.1]);
      tree.add(crown);
      crowns.push([crown, rand(i, 4) * TAU]);
      group.add(tree);
    }
    // Wind: the crowns lean a little, each in its own time.
    return { group, animate: (time) => { for (const [crown, phase] of crowns) { crown.rotation.z = 0.035 * Math.sin(time * 1.1 + phase); crown.rotation.x = 0.02 * Math.sin(time * 0.8 + phase * 2); } } };
  },
  palms() {
    const group = new THREE.Group();
    const trunk = paint('#8B6B48');
    const frond = paint('#3E9C5B');
    const tops = [];
    for (let i = 0; i < 6; i += 1) {
      const palm = new THREE.Group();
      palm.position.set(side(i, 1, 5, 14), 0, span(i, 2, -12, -2));
      palm.rotation.y = rand(i, 3) * TAU;
      for (let k = 0; k < 5; k += 1) part(palm, GEO.tube, trunk, [0.07 * k * k, 0.5 + k, 0], [0.17 - 0.012 * k, 1.06, 0.17 - 0.012 * k]);
      const top = new THREE.Group();
      top.position.set(1.12, 5.1, 0);
      for (let k = 0; k < 7; k += 1) {
        const stem = new THREE.Group();
        stem.rotation.y = (k / 7) * TAU;
        part(stem, GEO.ball, frond, [1.4, -0.2, 0], [1.6, 0.07, 0.42]).rotation.z = -0.38;
        top.add(stem);
      }
      palm.add(top);
      tops.push([top, rand(i, 4) * TAU]);
      group.add(palm);
    }
    return { group, animate: (time) => { for (const [top, phase] of tops) top.rotation.z = 0.05 * Math.sin(time * 1.2 + phase); } };
  },
  bushes() {
    const group = new THREE.Group();
    const greens = [paint('#4C9A52', { flatShading: true }), paint('#5DAA5E', { flatShading: true })];
    for (let i = 0; i < 9; i += 1) {
      const [x, z] = [side(i, 1, 2.8, 12), span(i, 2, -9, 1.5)];
      for (let k = 0; k < 3; k += 1) { const r = span(i * 3 + k, 3, 0.4, 0.75); part(group, GEO.leaf, greens[(i + k) % 2], [x + (k - 1) * 0.55, r * 0.75, z + span(i * 3 + k, 4, -0.2, 0.2)], [r, r * 0.85, r]); }
    }
    return { group };
  },
  rocks() {
    const group = new THREE.Group();
    const stone = [paint('#8C8F93', { flatShading: true }), paint('#A1A4A6', { flatShading: true })];
    for (let i = 0; i < 9; i += 1) {
      const height = span(i, 3, 0.3, 0.8);
      part(group, GEO.rock, stone[i % 2], [side(i, 1, 3, 13), height * 0.55, span(i, 2, -10, 1.5)], [span(i, 4, 0.4, 1.2), height, span(i, 5, 0.4, 1)]).rotation.y = rand(i, 6) * TAU;
    }
    return { group };
  },
  grass() {
    const count = 560;
    const blades = new THREE.InstancedMesh(GEO.blade, paint('#6DAE55'), count);
    const [place, turn, at, size] = [new THREE.Matrix4(), new THREE.Quaternion(), new THREE.Vector3(), new THREE.Vector3()];
    for (let i = 0; i < count; i += 1) {
      const height = span(i, 3, 0.08, 0.2);
      turn.setFromEuler(new THREE.Euler(span(i, 4, -0.2, 0.2), rand(i, 5) * TAU, span(i, 6, -0.2, 0.2)));
      place.compose(at.set(span(i, 1, -15, 15), height / 2, span(i, 2, -12, 3.6)), turn, size.set(0.028, height, 0.028));
      blades.setMatrixAt(i, place);
    }
    blades.receiveShadow = true;
    const group = new THREE.Group();
    group.add(blades);
    return { group };
  },
  houses() {
    const group = new THREE.Group();
    const walls = [paint('#EFE3CF'), paint('#E7C9A0')];
    const [tiles, door, lit] = [paint('#B5533C'), paint('#6B4A32'), paint('#FFE7A3', { emissive: '#FFD27A', emissiveIntensity: 0.9 })];
    [-15, -7, 8, 16].forEach((x, i) => {
      const house = new THREE.Group();
      house.position.set(x + span(i, 1, -1, 1), 0, span(i, 2, -18, -13));
      house.rotation.y = span(i, 3, -0.3, 0.3);
      part(house, GEO.box, walls[i % 2], [0, 1.3, 0], [3.6, 2.6, 3.2]);
      part(house, GEO.roof, tiles, [0, 3.45, 0], [2.9, 1.7, 2.9]).rotation.y = Math.PI / 4;
      part(house, GEO.box, door, [-0.6, 0.75, 1.61], [0.7, 1.5, 0.06]);
      part(house, GEO.box, lit, [0.9, 1.55, 1.61], [0.75, 0.7, 0.06]);
      group.add(house);
    });
    return { group };
  },
  /** An Indonesian graveyard: low mounds with a marker at the head and the foot, and frangipani trees. */
  graves() {
    const group = new THREE.Group();
    const [earth, stone, bark, leafy, flower] = [paint('#6B5843'), paint('#C8C5BB'), paint('#8A7A66'), paint('#5F9460', { flatShading: true }), paint('#FFF8E8')];
    const marker = (grave, z, height, tilt) => {
      const post = new THREE.Group();
      post.position.z = z;
      post.rotation.z = tilt;
      part(post, GEO.box, stone, [0, height / 2, 0], [0.3, height, 0.09]);
      part(post, GEO.tube, stone, [0, height, 0], [0.15, 0.09, 0.15]).rotation.x = Math.PI / 2;
      grave.add(post);
    };
    [-2.6, -5.2, -7.8, -10.4].forEach((z, row) => {
      for (let k = 0; k < 8; k += 1) {
        const index = row * 8 + k;
        const x = -9.1 + k * 2.6 + span(index, 1, -0.4, 0.4);
        if (row === 0 && Math.abs(x) < 2.6) continue;
        const grave = new THREE.Group();
        grave.position.set(x, 0, z + span(index, 2, -0.3, 0.3));
        grave.rotation.y = span(index, 3, -0.14, 0.14);
        part(grave, GEO.ball, earth, [0, 0.05, 0], [0.42, 0.2, 0.95]);
        marker(grave, -0.85, 0.62, span(index, 4, -0.12, 0.12));
        marker(grave, 0.85, 0.46, span(index, 5, -0.12, 0.12));
        group.add(grave);
      }
    });
    [[-6.6, -6.4], [7.4, -9.1], [-11.5, -11.6]].forEach(([x, z], i) => {
      const tree = new THREE.Group();
      tree.position.set(x, 0, z);
      part(tree, GEO.tube, bark, [0, 0.9, 0], [0.17, 1.8, 0.17]);
      for (let k = 0; k < 3; k += 1) {
        const angle = (k / 3) * TAU + i;
        const reach = [Math.cos(angle), Math.sin(angle)];
        const branch = part(tree, GEO.tube, bark, [reach[0] * 0.45, 2.15, reach[1] * 0.45], [0.09, 1.2, 0.09]);
        branch.rotation.set(reach[1] * 0.7, 0, -reach[0] * 0.7);
        part(tree, GEO.leaf, leafy, [reach[0] * 0.95, 2.85, reach[1] * 0.95], [0.72, 0.5, 0.72]);
        for (let f = 0; f < 3; f += 1) part(tree, GEO.ball, flower, [reach[0] * 0.95 + span(k * 3 + f, 6 + i, -0.5, 0.5), 3.15 + span(k * 3 + f, 7, -0.15, 0.15), reach[1] * 0.95 + span(k * 3 + f, 8, -0.5, 0.5)], [0.09, 0.09, 0.09]);
      }
      group.add(tree);
    });
    return { group };
  },
  fence() {
    const group = new THREE.Group();
    const wood = paint('#A78257');
    for (let x = -16.2; x <= 16.3; x += 1.35) part(group, GEO.box, wood, [x, 0.5, -12.4], [0.12, 1, 0.12]);
    for (const y of [0.4, 0.78]) part(group, GEO.box, wood, [0, y, -12.4], [33, 0.09, 0.06]);
    return { group };
  },
  clouds() {
    const group = new THREE.Group();
    const white = paint('#FFFFFF');
    const drifting = [];
    for (let i = 0; i < 7; i += 1) {
      const cloud = new THREE.Group();
      const size = span(i, 3, 2.4, 4.6);
      cloud.position.set(0, span(i, 1, 10, 17), span(i, 2, -70, -32));
      for (let k = 0; k < 4; k += 1) part(cloud, GEO.ball, white, [(k - 1.5) * size * 0.62, span(i * 4 + k, 4, -0.2, 0.5) * size * 0.3, 0], [size * span(i * 4 + k, 5, 0.6, 1), size * 0.5, size * 0.7], false);
      drifting.push([cloud, span(i, 6, -70, 70), span(i, 7, 0.25, 0.6)]);
      group.add(cloud);
    }
    return { group, animate: (time) => { for (const [cloud, start, speed] of drifting) cloud.position.x = wrap(start + time * speed, -75, 75); } };
  },
  birds() {
    const group = new THREE.Group();
    const dark = paint('#2B2F3A');
    const flock = [];
    for (let i = 0; i < 6; i += 1) {
      const bird = new THREE.Group();
      const wings = [-1, 1].map((sign) => {
        const wing = new THREE.Group();
        part(wing, GEO.box, dark, [sign * 0.28, 0, 0], [0.56, 0.03, 0.16], false);
        bird.add(wing);
        return [wing, sign];
      });
      flock.push({ bird, wings, x: span(i, 1, -22, 22), y: span(i, 2, 6, 9.5), z: span(i, 3, -18, -8), phase: rand(i, 4) * TAU });
      group.add(bird);
    }
    return {
      group,
      animate: (time) => {
        for (const { bird, wings, x, y, z, phase } of flock) {
          bird.position.set(wrap(x + time * 2, -24, 24), y + 0.3 * Math.sin(time * 1.3 + phase), z);
          for (const [wing, sign] of wings) wing.rotation.z = sign * (0.25 + 0.6 * Math.sin(time * 9 + phase));
        }
      },
    };
  },
  sun() {
    const group = new THREE.Group();
    part(group, GEO.ball, glow('#FFF1B8'), [0, 0, 0], [6, 6, 6], false);
    const halo = part(group, GEO.ball, glow('#FFE9A0', { transparent: true, opacity: 0.2, depthWrite: false }), [0, 0, 0], [11, 11, 11], false);
    group.position.set(-26, 14, -110);
    return { group, orb: true, animate: (time) => halo.scale.setScalar(11 + 0.5 * Math.sin(time * 1.4)) };
  },
  moon() {
    const group = new THREE.Group();
    part(group, GEO.ball, glow('#F3F0DC'), [0, 0, 0], [4.4, 4.4, 4.4], false);
    const crater = glow('#DAD6BD');
    for (const [x, y, r] of [[-1.3, 1, 0.9], [1.2, -0.6, 0.7], [0.2, 1.9, 0.5]]) part(group, GEO.ball, crater, [x, y, 3.75], [r, r, 0.4], false);
    const halo = part(group, GEO.ball, glow('#C9D6FF', { transparent: true, opacity: 0.13, depthWrite: false }), [0, 0, 0], [7.6, 7.6, 7.6], false);
    group.position.set(22, 14, -110);
    return { group, orb: true, animate: (time) => halo.scale.setScalar(7.6 + 0.3 * Math.sin(time * 0.9)) };
  },
  stars() {
    const group = new THREE.Group();
    const layers = [0, 1].map((layer) => {
      const places = new Float32Array(260 * 3);
      for (let i = 0; i < 260; i += 1) {
        // The camera looks down the stage and never far up, so the stars sit low in the sky it sees.
        const [turn, up] = [-Math.PI / 2 + span(i, layer * 10 + 1, -1.35, 1.35), span(i, layer * 10 + 2, 0.01, 0.34)];
        const flat = Math.sqrt(1 - up * up);
        places.set([Math.cos(turn) * flat * 260, up * 260, Math.sin(turn) * flat * 260], i * 3);
      }
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute('position', new THREE.BufferAttribute(places, 3));
      const material = new THREE.PointsMaterial({ color: '#FFFFFF', size: 1.4 + layer * 0.8, sizeAttenuation: false, transparent: true, depthWrite: false, fog: false });
      group.add(new THREE.Points(geometry, material));
      return material;
    });
    // The two layers twinkle against each other.
    return { group, animate: (time) => { layers[0].opacity = 0.7 + 0.25 * Math.sin(time * 1.3); layers[1].opacity = 0.7 - 0.25 * Math.sin(time * 1.3); } };
  },
};

/* ---------- weather ---------- */
// Each builder returns { group, animate(time), mist? }.

/** `count` particles that `move(index, time)` places every frame. */
function particles(count, material, move) {
  const places = new Float32Array(count * 3);
  const geometry = new THREE.BufferGeometry();
  const attribute = new THREE.BufferAttribute(places, 3);
  geometry.setAttribute('position', attribute);
  const cloud = new THREE.Points(geometry, material);
  cloud.frustumCulled = false;
  return {
    group: cloud,
    animate: (time) => { for (let i = 0; i < count; i += 1) places.set(move(i, time), i * 3); attribute.needsUpdate = true; },
  };
}
const speck = (color, size, extra = {}) => new THREE.PointsMaterial({ color, size, map: dot(), transparent: true, depthWrite: false, ...extra });

const EFFECTS = {
  rain() {
    const count = 420;
    const places = new Float32Array(count * 6);
    const geometry = new THREE.BufferGeometry();
    const attribute = new THREE.BufferAttribute(places, 3);
    geometry.setAttribute('position', attribute);
    const group = new THREE.LineSegments(geometry, new THREE.LineBasicMaterial({ color: '#CFE4F5', transparent: true, opacity: 0.55 }));
    group.frustumCulled = false;
    return {
      group,
      animate: (time) => {
        for (let i = 0; i < count; i += 1) {
          const fallen = (span(i, 2, 0, 13) + time * 17) % 13;
          const [x, y, z] = [span(i, 1, -15, 15) + fallen * 0.08, 13 - fallen, span(i, 3, -11, 6)];
          places.set([x, y, z, x - 0.04, y + 0.45, z], i * 6);
        }
        attribute.needsUpdate = true;
      },
    };
  },
  snow: () => particles(320, speck('#FFFFFF', 0.17), (i, time) => [span(i, 1, -15, 15) + 0.5 * Math.sin(time * 0.7 + i), 12 - ((span(i, 2, 0, 12) + time * span(i, 4, 0.8, 1.6)) % 12), span(i, 3, -11, 6)]),
  leaves: () => particles(60, speck('#D8862B', 0.24), (i, time) => [wrap(span(i, 1, -15, 15) + time * 1.1 + 0.4 * Math.sin(time * 2 + i), -15, 15), 9 - ((span(i, 2, 0, 9) + time * 1.4) % 9), span(i, 3, -9, 4)]),
  dust: () => particles(90, speck('#FFF2CF', 0.08, { opacity: 0.55 }), (i, time) => [span(i, 1, -10, 10) + 0.6 * Math.sin(time * 0.3 + i), span(i, 2, 0.3, 6) + 0.4 * Math.sin(time * 0.4 + i * 2), span(i, 3, -6, 5)]),
  bubbles: () => particles(70, speck('#E4F6FF', 0.22, { opacity: 0.6 }), (i, time) => [span(i, 1, -10, 10) + 0.25 * Math.sin(time * 2.2 + i), (span(i, 2, 0, 8) + time * span(i, 4, 0.8, 1.6)) % 8, span(i, 3, -6, 4)]),
  fireflies() {
    const count = 46;
    const tint = new Float32Array(count * 3);
    const made = particles(count, speck('#FFFFFF', 0.3, { vertexColors: true, blending: THREE.AdditiveBlending, fog: false }), (i, time) => {
      const phase = rand(i, 4) * TAU;
      return [span(i, 1, -9, 9) + 0.6 * Math.sin(time * 0.5 + phase), span(i, 2, 0.4, 2.8) + 0.3 * Math.sin(time * 0.9 + phase * 2), span(i, 3, -8, 2.5) + 0.6 * Math.cos(time * 0.4 + phase)];
    });
    const colours = new THREE.BufferAttribute(tint, 3);
    made.group.geometry.setAttribute('color', colours);
    const move = made.animate;
    made.animate = (time) => {
      move(time);
      // Each one lights up and goes dark in its own rhythm.
      for (let i = 0; i < count; i += 1) { const lit = Math.max(0, Math.sin(time * 2.2 + rand(i, 5) * TAU)) ** 2; tint.set([0.9 * lit, lit, 0.4 * lit], i * 3); }
      colours.needsUpdate = true;
    };
    return made;
  },
  mist() {
    const group = new THREE.Group();
    const wisps = [];
    for (let i = 0; i < 20; i += 1) {
      const material = new THREE.SpriteMaterial({ map: dot(), transparent: true, opacity: 0.2, depthWrite: false, fog: false });
      const wisp = new THREE.Sprite(material);
      wisp.scale.set(span(i, 4, 10, 16), span(i, 5, 2.2, 3.4), 1);
      wisp.position.set(0, span(i, 2, 0.4, 1.5), span(i, 3, -12, 2.5));
      wisps.push([wisp, material, span(i, 1, -18, 18), (i % 2 ? 1 : -1) * span(i, 6, 0.2, 0.5), rand(i, 7) * TAU]);
      group.add(wisp);
    }
    return {
      group,
      mist: true,
      tint: (color) => { for (const [, material] of wisps) material.color.copy(color); },
      animate: (time) => { for (const [wisp, material, start, speed, phase] of wisps) { wisp.position.x = wrap(start + time * speed, -19, 19); material.opacity = 0.17 + 0.06 * Math.sin(time * 0.6 + phase); } },
    };
  },
};

/* ---------- the world ---------- */

const SKY_VERTEX = 'varying vec3 vDirection; void main() { vDirection = normalize(position); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }';
const SKY_FRAGMENT = 'uniform vec3 top; uniform vec3 horizon; varying vec3 vDirection; void main() { float height = clamp(vDirection.y * 1.7, 0.0, 1.0); gl_FragColor = vec4(mix(horizon, top, pow(height, 0.65)), 1.0);\n#include <colorspace_fragment>\n}';

export class FilmWorld {
  constructor(scene) {
    this.scene = scene;
    this.skyColors = { top: { value: new THREE.Color() }, horizon: { value: new THREE.Color() } };
    this.dome = new THREE.Mesh(new THREE.SphereGeometry(300, 32, 16), new THREE.ShaderMaterial({ uniforms: this.skyColors, vertexShader: SKY_VERTEX, fragmentShader: SKY_FRAGMENT, side: THREE.BackSide, depthWrite: false, fog: false }));
    this.dome.renderOrder = -10;
    this.haze = new THREE.Fog('#ffffff', 30, 150);

    this.skyLight = new THREE.HemisphereLight();
    this.sun = new THREE.DirectionalLight();
    this.sun.castShadow = true;
    this.sun.shadow.mapSize.set(2048, 2048);
    Object.assign(this.sun.shadow.camera, { left: -18, right: 18, top: 18, bottom: -18, near: 1, far: 70 });
    this.sun.shadow.bias = -0.0004;
    this.sun.shadow.normalBias = 0.03;
    const fill = new THREE.DirectionalLight('#ffffff', 0.4);
    fill.position.set(-6, 5, 9);

    this.groundColor = paint('#7DB85C', { map: mottled(1, 44) });
    this.ground = new THREE.Mesh(new THREE.PlaneGeometry(440, 440), this.groundColor);
    this.ground.rotation.x = -Math.PI / 2;
    this.ground.receiveShadow = true;

    // Water is a sheet of flat-shaded facets that the waves lift and drop.
    this.waterColor = new THREE.MeshStandardMaterial({ color: '#2A86BB', roughness: 0.32, metalness: 0.05, flatShading: true });
    this.water = new THREE.Mesh(new THREE.PlaneGeometry(190, 190, 96, 96), this.waterColor);
    this.water.rotation.x = -Math.PI / 2;
    this.water.receiveShadow = true;
    this.waterRest = Float32Array.from(this.water.geometry.attributes.position.array);

    this.room = this.buildRoom();
    this.arena = this.buildArena();
    this.concert = this.buildConcert();
    scene.add(this.dome, this.skyLight, this.sun, this.sun.target, fill, this.ground, this.water, this.room, this.arena, this.concert.group);
    this.scenery = new Map();
    this.effects = new Map();
    this.shown = { backdrop: null, scenery: '', effect: '' };
    this.moving = [];
  }

  buildRoom() {
    const room = new THREE.Group();
    this.floorColor = paint('#C69F70', { map: mottled(7, 10) });
    const floor = part(room, new THREE.PlaneGeometry(70, 40), this.floorColor, [0, 0, 4], [1, 1, 1]);
    floor.rotation.x = -Math.PI / 2;
    floor.castShadow = false;
    this.wallColor = paint('#EFE5CF');
    part(room, new THREE.PlaneGeometry(70, 24), this.wallColor, [0, 12, -7], [1, 1, 1]).castShadow = false;
    part(room, GEO.box, paint('#FBF6EA'), [0, 0.16, -6.94], [70, 0.32, 0.1]);
    part(room, GEO.box, paint('#FBF6EA'), [-4.6, 3.5, -6.93], [3.3, 2.7, 0.12]);
    part(room, GEO.box, paint('#BFE3F7', { emissive: '#BFE3F7', emissiveIntensity: 0.5 }), [-4.6, 3.5, -6.9], [2.9, 2.3, 0.12]);
    part(room, GEO.box, paint('#8A6B4A'), [4.8, 3.7, -6.93], [1.9, 1.4, 0.1]);
    part(room, GEO.box, paint('#E9D9B8'), [4.8, 3.7, -6.9], [1.6, 1.1, 0.1]);
    part(room, new THREE.CylinderGeometry(1, 1, 1, 48), paint('#B5533C'), [0, 0.012, 0.6], [3.4, 0.02, 2.3]).castShadow = false;
    return room;
  }

  /** A sports hall: a court with its lines, and stands full of people behind it. */
  buildArena() {
    const arena = new THREE.Group();
    const flat = (color, size, at) => { const mesh = part(arena, new THREE.PlaneGeometry(size[0], size[1]), paint(color), at, [1, 1, 1]); mesh.rotation.x = -Math.PI / 2; mesh.castShadow = false; return mesh; };
    flat('#2F6F4A', [80, 50], [0, 0, 2]);
    flat('#3F9160', [16, 8.5], [0, 0.01, 0.4]);
    const line = paint('#F4F6F2');
    for (const [x, z, w, d] of [[0, -3.85, 16, 0.1], [0, 4.65, 16, 0.1], [-8, 0.4, 0.1, 8.6], [8, 0.4, 0.1, 8.6], [0, 0.4, 0.1, 8.6]]) part(arena, GEO.box, line, [x, 0.02, z], [w, 0.02, d], false);
    part(arena, new THREE.PlaneGeometry(90, 30), paint('#262B38'), [0, 15, -17], [1, 1, 1]).castShadow = false;
    const tiers = [paint('#B5533C'), paint('#2F4B6E')];
    const shirts = ['#F5CF45', '#FFFFFF', '#C0392B', '#3F7FB5', '#F2A65A'].map((color) => paint(color));
    for (let row = 0; row < 5; row += 1) {
      part(arena, GEO.box, tiers[row % 2], [0, 0.5 + row * 0.9, -7.6 - row * 1.6], [46, 0.9, 1.6], false);
      // The crowd: one head and shoulders per seat, in the colours of a full house.
      for (let seat = 0; seat < 38; seat += 1) {
        const index = row * 38 + seat;
        if (rand(index, 3) < 0.12) continue;
        part(arena, GEO.ball, shirts[Math.floor(rand(index, 1) * shirts.length)], [-21.5 + seat * 1.16 + span(index, 2, -0.15, 0.15), 1.25 + row * 0.9, -7.6 - row * 1.6], [0.3, 0.36, 0.3], false);
      }
    }
    return arena;
  }

  /** A concert stage at night: a platform, a truss of lamps and beams of light that sweep. */
  buildConcert() {
    const group = new THREE.Group();
    const dark = paint('#1D1F29');
    part(group, GEO.box, dark, [0, 0.35, -5.5], [18, 0.7, 5]);
    for (const x of [-8.6, 8.6]) part(group, GEO.box, dark, [x, 4, -7.6], [0.35, 8, 0.35]);
    part(group, GEO.box, dark, [0, 7.9, -7.6], [17.6, 0.35, 0.35]);
    part(group, new THREE.PlaneGeometry(17, 7), paint('#2B1F3A'), [0, 4.2, -7.9], [1, 1, 1]).castShadow = false;
    const colours = ['#FFE08A', '#FF8A7A', '#8AD1FF', '#B6FF9C', '#FFE08A'];
    const beams = colours.map((color, index) => {
      const lamp = new THREE.Group();
      lamp.position.set(-7 + index * 3.5, 7.7, -7.4);
      part(lamp, GEO.ball, glow(color), [0, 0, 0], [0.28, 0.28, 0.28], false);
      // The beam hangs from the lamp: a long cone of light, wide where it lands.
      const beam = part(lamp, new THREE.ConeGeometry(1, 1, 20, 1, true), glow(color, { transparent: true, opacity: 0.16, depthWrite: false, side: THREE.DoubleSide }), [0, -4.4, 0], [1.7, 8.8, 1.7], false);
      beam.renderOrder = 5;
      group.add(lamp);
      return [lamp, index];
    });
    return {
      group,
      animate: (time) => { for (const [lamp, index] of beams) { lamp.rotation.z = 0.32 * Math.sin(time * 0.9 + index * 1.3); lamp.rotation.x = 0.3 + 0.18 * Math.sin(time * 0.7 + index); } },
    };
  }

  made(kinds, builders, name) {
    if (!kinds.has(name) && builders[name]) {
      const built = builders[name]();
      built.group.visible = false;
      this.scene.add(built.group);
      kinds.set(name, built);
    }
    return kinds.get(name);
  }

  /** Sets the place a shot plays in: its light, its ground, its set dressing and its weather. */
  show(shot) {
    const id = BACKDROPS[shot.backdrop] ? shot.backdrop : 'day';
    const place = BACKDROPS[id];
    const scenery = (shot.scenery || []).join(',');
    const effect = shot.effect || '';
    if (this.shown.backdrop === id && this.shown.scenery === scenery && this.shown.effect === effect) return;
    this.shown = { backdrop: id, scenery, effect };

    this.skyColors.top.value.set(place.top);
    this.skyColors.horizon.value.set(place.horizon);
    this.skyLight.color.set(place.sky[0]);
    this.skyLight.groundColor.set(place.sky[1]);
    this.skyLight.intensity = place.sky[2];
    this.sun.color.set(place.sun.color);
    this.sun.intensity = place.sun.power;
    this.sun.position.set(...place.sun.at);

    this.ground.visible = !!place.ground;
    if (place.ground) this.groundColor.color.set(place.ground);
    this.water.visible = !!place.water;
    if (place.water) this.waterColor.color.set(place.water);
    this.room.visible = !!place.wall;
    this.arena.visible = !!place.arena;
    this.concert.group.visible = !!place.concert;

    const weather = effect ? this.made(this.effects, EFFECTS, effect) : null;
    // Mist is thick air as well as wisps: it brings the haze much closer.
    const haze = weather?.mist && place.haze ? [5, 52] : place.haze;
    this.scene.fog = haze ? this.haze : null;
    if (haze) { this.haze.color.set(place.horizon); this.haze.near = haze[0]; this.haze.far = haze[1]; }
    weather?.tint?.(new THREE.Color(place.horizon).lerp(new THREE.Color('#ffffff'), 0.4));

    this.moving = place.concert ? [this.concert] : [];
    for (const built of this.scenery.values()) built.group.visible = false;
    for (const built of this.effects.values()) built.group.visible = false;
    for (const name of shot.scenery || []) {
      const built = this.made(this.scenery, SCENERY, name);
      if (!built) continue;
      built.group.visible = true;
      if (built.orb) built.group.position.y = place.orb;
      if (built.animate) this.moving.push(built);
    }
    if (weather) { weather.group.visible = true; this.moving.push(weather); }
  }

  /** Moves everything that moves by itself to where it is at `time`. */
  tick(time, camera) {
    this.dome.position.copy(camera.position);
    if (this.water.visible) {
      const places = this.water.geometry.attributes.position;
      const [rest, now] = [this.waterRest, places.array];
      for (let i = 0; i < now.length; i += 3) {
        const [x, y] = [rest[i], rest[i + 1]];
        now[i + 2] = 0.07 * Math.sin(x * 0.55 + time * 1.1) + 0.05 * Math.sin(y * 0.7 + time * 0.8) + 0.08 * Math.sin((x + y) * 0.25 + time * 0.5);
      }
      places.needsUpdate = true;
    }
    for (const built of this.moving) built.animate(time);
  }
}
