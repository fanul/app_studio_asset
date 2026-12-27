// Centre canvas of the asset editor: a reference board, not a 3D renderer. It shows the
// stored image for the chosen view and draws the manifest's geometry on top of it.

import { h, s, clear, drag, uid, pointer, add } from './dom.js';
import { icon } from './icons.js';
import { t, tOr } from './i18n.js';
import { api, mediaUrl } from './api.js';
import { state, on, emit, run, edit } from './store.js';

const BOARD = 1000;
const INSET = 100;
const SIDE = BOARD - 2 * INSET;
const ORBIT = ['front', 'three_quarter', 'side', 'back'];
const camera = { zoom: 1, x: 0, y: 0 };
let orbiting = false;
let split = 0.5;
let before = { snapshotId: null, manifest: null };

const round3 = (value) => Math.round(value * 1000) / 1000;
const clamp01 = (value) => Math.min(1, Math.max(0, value));
const viewImage = (asset, view) => asset?.reference_images.find((image) => image.view === view)?.file || null;

/** Where the subject sits on the board, and how asset units map to board pixels. */
function frame(asset) {
  const image = { x: INSET, y: INSET, size: SIDE };
  if (asset.item) {
    const { width, height } = asset.item.dimensions;
    const scale = SIDE / Math.max(width, height, 0.001);
    const box = { w: Math.max(width, 0.001) * scale, h: Math.max(height, 0.001) * scale };
    return { image, box: { x: BOARD / 2 - box.w / 2, y: BOARD / 2 - box.h / 2, ...box }, perUnit: scale, unit: asset.item.scale_unit };
  }
  if (asset.character) return { image, box: { x: INSET, y: INSET, w: SIDE, h: SIDE }, perUnit: SIDE / Math.max(asset.character.height_units, 0.001), unit: asset.character.scale_unit };
  return { image, box: { x: INSET, y: INSET, w: SIDE, h: SIDE }, perUnit: null, unit: '' };
}

const toBoard = (box, position) => ({ x: box.x + position.x * box.w, y: box.y + position.y * box.h });

function boardPoint(group, event) {
  const matrix = group.getScreenCTM().inverse();
  return new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix);
}

function backdrop() {
  const id = uid('checker');
  const pattern = s('pattern', { id, width: 40, height: 40, patternUnits: 'userSpaceOnUse' },
    s('rect', { width: 40, height: 40, fill: '#ffffff' }), s('rect', { width: 20, height: 20, fill: '#e2e8f0' }), s('rect', { x: 20, y: 20, width: 20, height: 20, fill: '#e2e8f0' }));
  const fill = { light: '#f8fafc', dark: '#0f172a', transparent: 'none', checkerboard: `url(#${id})` }[state.background];
  return [s('defs', {}, pattern), s('rect', { class: `board-bg is-${state.background}`, x: 0, y: 0, width: BOARD, height: BOARD, fill, rx: 8 })];
}

function grid() {
  const lines = [];
  for (let at = 0; at <= BOARD; at += 50) {
    const major = at % 250 === 0;
    lines.push(s('line', { x1: at, y1: 0, x2: at, y2: BOARD, class: major ? 'grid-major' : 'grid-minor' }), s('line', { x1: 0, y1: at, x2: BOARD, y2: at, class: major ? 'grid-major' : 'grid-minor' }));
  }
  return s('g', { class: 'grid', 'aria-hidden': 'true' }, lines);
}

function scaleReference(geometry) {
  if (!geometry.perUnit) return null;
  const step = [1, 0.5, 0.25, 0.1, 0.05].find((size) => size * geometry.perUnit <= 420) || 0.05;
  const length = step * geometry.perUnit;
  return s('g', { class: 'scale-ref', transform: `translate(${INSET}, ${BOARD - 42})` },
    s('path', { d: `M0 -8 V8 M0 0 H${length} M${length} -8 V8` }),
    s('text', { x: length + 12, y: 6, text: t('canvas.scale', { value: step, unit: geometry.unit || t('canvas.units') }) }));
}

/** A draggable, keyboard-nudgeable point. Shape differs by kind, so colour is never the only cue. */
function marker({ key, kind, label, position, box, group, onMove }) {
  const point = toBoard(box, position);
  const selected = state.selection?.kind === kind && state.selection.id === key.split(':').pop();
  const shape = {
    pivot: s('path', { d: 'M-14 0 H14 M0 -14 V14', class: 'marker-shape' }),
    anchor: s('circle', { r: 8, class: 'marker-shape' }),
    attach: s('path', { d: 'M0 -10 L10 0 L0 10 L-10 0 Z', class: 'marker-shape' }),
    slot: s('rect', { x: -8, y: -8, width: 16, height: 16, class: 'marker-shape' }),
  }[kind === 'anchor' && key.startsWith('attach') ? 'attach' : kind];
  const node = s('g', { class: `marker marker-${kind}${selected ? ' is-selected' : ''}`, transform: `translate(${point.x}, ${point.y})`, tabindex: 0, role: 'button', 'aria-label': t('canvas.marker', { name: label, x: position.x, y: position.y }), 'data-key': key },
    s('circle', { r: 26, class: 'marker-hit' }), selected ? s('circle', { r: 16, class: 'marker-ring' }) : null, shape,
    s('text', { x: 14, y: -12, text: label }));
  const commit = (next) => onMove({ x: round3(clamp01(next.x)), y: round3(clamp01(next.y)) });
  drag(node, {
    start: () => ({ next: position }),
    move: (event, context) => {
      const at = boardPoint(group, event);
      context.next = { x: (at.x - box.x) / box.w, y: (at.y - box.y) / box.h };
      const shown = toBoard(box, { x: clamp01(context.next.x), y: clamp01(context.next.y) });
      node.setAttribute('transform', `translate(${shown.x}, ${shown.y})`);
    },
    end: (event, context, moved) => {
      state.selection = { kind, id: key.split(':').pop() };
      if (moved) commit(context.next); else emit('view');
    },
  });
  node.addEventListener('keydown', (event) => {
    const step = event.shiftKey ? 0.05 : 0.01;
    const delta = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[event.key];
    if (!delta) return;
    event.preventDefault();
    commit({ x: position.x + delta[0], y: position.y + delta[1] });
  });
  return node;
}

function rectOverlay(box, rect, className, label) {
  if (!rect) return null;
  const at = toBoard(box, rect);
  return s('g', { class: className }, s('rect', { x: at.x, y: at.y, width: rect.width * box.w, height: rect.height * box.h }), s('text', { x: at.x + 6, y: at.y - 8, text: label }));
}

function overlays(asset, geometry, group) {
  const { box } = geometry;
  const show = state.overlays;
  const nodes = [];
  const item = asset.item;
  const character = asset.character;
  if (show.bounds) nodes.push(rectOverlay(box, item?.bounding_box || { x: 0, y: 0, width: 1, height: 1 }, 'overlay-bounds', t('overlay.bounds')));
  if (show.collision) nodes.push(rectOverlay(box, item?.collision_bounds || character?.body_bounds, 'overlay-collision', t('overlay.collision')));
  if (show.skeleton && character) {
    const find = (id) => [...character.hand_slots, ...character.outfit_slots, ...character.accessory_slots].find((slot) => slot.id === id);
    const bones = [['head', 'torso'], ['torso', 'legs'], ['legs', 'feet'], ['torso', 'right-hand'], ['torso', 'left-hand']];
    nodes.push(s('g', { class: 'overlay-skeleton' }, bones.map(([from, to]) => {
      const [a, b] = [find(from), find(to)];
      if (!a || !b) return null;
      const [p, q] = [toBoard(box, a.position), toBoard(box, b.position)];
      return s('line', { x1: p.x, y1: p.y, x2: q.x, y2: q.y });
    })));
  }
  const move = (path, id) => (position) => edit((draft) => {
    const target = path.split('.').reduce((value, key) => value[key], draft).find((entry) => entry.id === id);
    if (target) target.position = position;
  }, { source: 'structure' });
  if (show.anchors && item) {
    for (const anchor of item.grip_anchors) nodes.push(marker({ key: `grip:${anchor.id}`, kind: 'anchor', label: tOr(`slot.${anchor.id}`, anchor.id), position: anchor.position, box, group, onMove: move('item.grip_anchors', anchor.id) }));
    for (const anchor of item.attachment_anchors) nodes.push(marker({ key: `attach:${anchor.id}`, kind: 'anchor', label: tOr(`slot.${anchor.id}`, anchor.id), position: anchor.position, box, group, onMove: move('item.attachment_anchors', anchor.id) }));
  }
  if (show.anchors && character) {
    for (const [path, slots] of [['character.hand_slots', character.hand_slots], ['character.outfit_slots', character.outfit_slots], ['character.accessory_slots', character.accessory_slots]]) {
      for (const slot of slots) nodes.push(marker({ key: `${path}:${slot.id}`, kind: 'slot', label: tOr(`slot.${slot.id}`, slot.id), position: slot.position, box, group, onMove: move(path, slot.id) }));
    }
  }
  if (show.pivot && item?.pivot) nodes.push(marker({ key: 'pivot:pivot', kind: 'pivot', label: t('field.pivot'), position: item.pivot, box, group, onMove: (position) => edit((draft) => { draft.item.pivot = position; }, { source: 'structure' }) }));
  return nodes;
}

/** Items fitted to the character's slots, drawn to scale from the saved attachment presets. */
function fitPreview(asset, geometry, group) {
  if (!asset.character || !state.overlays.fit) return [];
  return asset.attachments.map((attachment, index) => {
    const item = state.catalog.find((view) => view.asset.id === attachment.item_asset_id)?.asset;
    const slot = [...asset.character.hand_slots, ...asset.character.outfit_slots, ...asset.character.accessory_slots].find((entry) => entry.id === attachment.slot);
    const anchor = item?.item && [...item.item.grip_anchors, ...item.item.attachment_anchors].find((entry) => entry.id === attachment.anchor);
    if (!item?.item || !slot || !anchor) return null;
    const scale = geometry.perUnit * attachment.offset.scale;
    const size = { w: item.item.dimensions.width * scale, h: item.item.dimensions.height * scale };
    const pin = toBoard(geometry.box, slot.position);
    const hold = { x: pin.x + attachment.offset.x * geometry.perUnit, y: pin.y + attachment.offset.y * geometry.perUnit };
    const corner = { x: hold.x - anchor.position.x * size.w, y: hold.y - anchor.position.y * size.h };
    const square = Math.max(size.w, size.h);
    const file = viewImage(item, state.view) || viewImage(item, 'front') || item.thumbnail;
    const node = s('g', { class: `fit-item${attachment.clipping ? ' is-clipping' : ''}`, transform: `rotate(${attachment.offset.rotation + anchor.rotation}, ${hold.x}, ${hold.y})` },
      file ? s('image', { href: mediaUrl(file), x: corner.x + size.w / 2 - square / 2, y: corner.y + size.h / 2 - square / 2, width: square, height: square }) : null,
      s('rect', { class: 'fit-box', x: corner.x, y: corner.y, width: size.w, height: size.h }),
      s('title', { text: t('canvas.fit_item', { item: item.name, slot: tOr(`slot.${attachment.slot}`, attachment.slot) }) }),
      attachment.clipping ? s('text', { class: 'fit-warning', x: corner.x, y: corner.y - 10, text: t('relations.clipping') }) : null);
    // Dragging the fitted item edits the stored offset, in the character's own units.
    drag(node, {
      start: (event) => ({ from: boardPoint(group, event), offset: { ...attachment.offset } }),
      move: (event, context) => {
        const at = boardPoint(group, event);
        context.next = { x: round3(context.offset.x + (at.x - context.from.x) / geometry.perUnit), y: round3(context.offset.y + (at.y - context.from.y) / geometry.perUnit) };
        node.setAttribute('transform', `translate(${at.x - context.from.x}, ${at.y - context.from.y}) rotate(${attachment.offset.rotation + anchor.rotation}, ${hold.x}, ${hold.y})`);
      },
      end: (event, context, moved) => { if (moved && context.next) edit((draft) => Object.assign(draft.attachments[index].offset, context.next), { source: 'structure' }); },
    });
    return node;
  });
}

function subject(asset, view, geometry) {
  const file = viewImage(asset, view);
  if (file) return s('image', { href: mediaUrl(file), x: geometry.image.x, y: geometry.image.y, width: geometry.image.size, height: geometry.image.size, class: 'subject' });
  return s('g', { class: 'no-view' },
    s('rect', { x: geometry.image.x, y: geometry.image.y, width: geometry.image.size, height: geometry.image.size, rx: 12 }),
    s('text', { x: BOARD / 2, y: BOARD / 2, 'text-anchor': 'middle', text: t('canvas.no_view', { view: t(`view.${view}`) }) }));
}

function board(asset) {
  const geometry = frame(asset);
  const group = s('g', { transform: `translate(${camera.x}, ${camera.y}) scale(${camera.zoom})` });
  const svg = s('svg', { class: `board${orbiting ? ' is-orbit' : ''}`, viewBox: `0 0 ${BOARD} ${BOARD}`, role: 'img', 'aria-label': t('canvas.board_label', { name: asset.name, view: t(`view.${state.view}`) }) }, group);
  add(group, ...backdrop());
  if (state.overlays.grid) add(group, grid());

  if (state.canvasMode === 'before_after') {
    const clipId = uid('clip');
    const edge = INSET + split * SIDE;
    add(group, 
      s('defs', {}, s('clipPath', { id: clipId }, s('rect', { x: 0, y: 0, width: edge, height: BOARD }))),
      subject(asset, state.view, geometry),
      before.manifest ? s('g', { 'clip-path': `url(#${clipId})` }, s('rect', { x: 0, y: 0, width: BOARD, height: BOARD, class: 'before-cover' }), subject(before.manifest, state.view, geometry)) : null,
      s('text', { class: 'split-label', x: INSET, y: INSET - 16, text: before.manifest ? t('canvas.before', { version: before.manifest.version }) : t('canvas.no_before') }),
      s('text', { class: 'split-label', x: BOARD - INSET, y: INSET - 16, 'text-anchor': 'end', text: t('canvas.after') }));
    const handle = s('g', { class: 'split-handle', transform: `translate(${edge}, 0)`, tabindex: 0, role: 'slider', 'aria-label': t('canvas.split'), 'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-valuenow': Math.round(split * 100) },
      s('line', { x1: 0, y1: 40, x2: 0, y2: BOARD - 40 }), s('rect', { x: -26, y: BOARD / 2 - 40, width: 52, height: 80, rx: 8 }), s('path', { d: `M-8 ${BOARD / 2 - 12} l-8 12 8 12 M8 ${BOARD / 2 - 12} l8 12 -8 12` }));
    drag(handle, {
      move: (event) => { split = clamp01((boardPoint(group, event).x - INSET) / SIDE); handle.setAttribute('transform', `translate(${INSET + split * SIDE}, 0)`); },
      end: () => renderCanvas(),
    });
    handle.addEventListener('keydown', (event) => {
      const delta = { ArrowLeft: -0.05, ArrowRight: 0.05 }[event.key];
      if (delta) { event.preventDefault(); split = clamp01(split + delta); renderCanvas(); }
    });
    add(group, handle);
  } else {
    add(group, subject(asset, state.view, geometry), ...fitPreview(asset, geometry, group), ...overlays(asset, geometry, group));
  }
  if (state.overlays.scale) add(group, scaleReference(geometry));

  // Background drag pans; in orbit mode it steps through the turnaround views instead.
  drag(svg, {
    start: (event) => (event.target.closest('.marker, .fit-item, .split-handle') ? false : { x: camera.x, y: camera.y, view: state.view }),
    move: (event, context, delta) => {
      if (orbiting || event.altKey) {
        const vertical = Math.abs(delta.y) > Math.abs(delta.x) * 1.5 && Math.abs(delta.y) > 60;
        const start = Math.max(0, ORBIT.indexOf(context.view));
        const next = vertical ? (delta.y < 0 ? 'top' : 'bottom') : ORBIT[(((start + Math.round(delta.x / 70)) % ORBIT.length) + ORBIT.length) % ORBIT.length];
        if (next !== state.view) {
          // Swap the image in place; the full redraw waits until the pointer is released.
          state.view = next;
          const file = viewImage(asset, next);
          if (file) svg.querySelector('image.subject')?.setAttribute('href', mediaUrl(file));
        }
        return;
      }
      const scale = BOARD / svg.getBoundingClientRect().width;
      camera.x = context.x + delta.x * scale;
      camera.y = context.y + delta.y * scale;
      group.setAttribute('transform', `translate(${camera.x}, ${camera.y}) scale(${camera.zoom})`);
    },
    end: (event, context) => { if (context.view !== state.view) emit('view'); },
  });
  svg.addEventListener('wheel', (event) => {
    event.preventDefault();
    const at = new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.getScreenCTM().inverse());
    zoomAt(camera.zoom * (event.deltaY < 0 ? 1.1 : 1 / 1.1), at);
  }, { passive: false });
  return svg;
}

function zoomAt(zoom, at = { x: BOARD / 2, y: BOARD / 2 }) {
  const next = Math.min(8, Math.max(0.25, zoom));
  camera.x = at.x - ((at.x - camera.x) / camera.zoom) * next;
  camera.y = at.y - ((at.y - camera.y) / camera.zoom) * next;
  camera.zoom = next;
  renderCanvas();
}

function toggle(labelKey, pressed, onClick, { iconName, params } = {}) {
  const label = t(labelKey, params);
  return h('button', { class: `btn ${iconName ? 'btn-icon' : ''} ${pressed ? 'is-on' : 'btn-ghost'}`, type: 'button', 'aria-pressed': String(pressed), 'aria-label': iconName ? label : null, title: iconName ? label : null, onClick }, iconName ? icon(iconName, 18) : label);
}

function toolbar() {
  const backgrounds = ['light', 'dark', 'transparent', 'checkerboard'];
  const backgroundId = uid('bg');
  return h('div', { class: 'canvas-toolbar', role: 'toolbar', 'aria-label': t('canvas.toolbar') },
    h('div', { class: 'segmented', role: 'group', 'aria-label': t('canvas.views') }, state.meta.views.map((view, index) => h('button', { class: `btn ${state.view === view ? 'is-on' : 'btn-ghost'}`, type: 'button', 'aria-pressed': String(state.view === view), title: t('canvas.view_shortcut', { key: index + 1 }), onClick: () => run('view.set', view) }, t(`view.${view}`)))),
    toggle('canvas.orbit', orbiting, () => { orbiting = !orbiting; renderCanvas(); }, { iconName: 'orbit' }),
    h('div', { class: 'segmented', role: 'group', 'aria-label': t('canvas.zoom') },
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('canvas.zoom_out'), title: t('canvas.zoom_out'), onClick: () => run('zoom.out') }, icon('minus', 18)),
      h('output', { class: 'zoom-value', text: `${Math.round(camera.zoom * 100)}%` }),
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('canvas.zoom_in'), title: t('canvas.zoom_in'), onClick: () => run('zoom.in') }, icon('plus', 18)),
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('canvas.fit'), title: t('canvas.fit'), onClick: () => run('zoom.fit') }, icon('fit', 18))),
    h('div', { class: 'inline-field' }, h('label', { for: backgroundId, text: t('canvas.background') }),
      h('select', { id: backgroundId, onChange: (event) => { state.background = event.target.value; renderCanvas(); } }, backgrounds.map((value) => h('option', { value, text: t(`background.${value}`), selected: state.background === value })))),
    h('details', { class: 'menu' }, h('summary', { class: 'btn btn-ghost' }, icon('eye', 18), t('canvas.overlays')),
      h('div', { class: 'menu-body' }, Object.keys(state.overlays).map((key) => {
        const id = uid('ov');
        return h('div', { class: 'choice' }, h('input', { type: 'checkbox', id, checked: state.overlays[key], onChange: (event) => { state.overlays[key] = event.target.checked; renderCanvas(); } }), h('label', { for: id, text: t(`overlay.${key}`) }));
      }))),
    h('div', { class: 'segmented', role: 'group', 'aria-label': t('canvas.mode') }, ['board', 'before_after', 'compare'].map((mode) => toggle(`canvas.mode_${mode}`, state.canvasMode === mode, () => run('canvas.mode', mode)))),
    unsavedBadge());
}

function unsavedBadge() {
  return state.unsaved
    ? h('span', { class: 'badge badge-warn', id: 'unsaved-badge' }, icon('info', 14), t('status.unsaved'))
    : h('span', { class: 'badge', id: 'unsaved-badge' }, icon('check', 14), t('status.versioned'));
}

function compareSide(asset, which, sideKey) {
  const variant = asset.variants.find((entry) => entry.id === which);
  const file = variant?.reference_images.find((image) => image.view === state.view)?.file || viewImage(asset, state.view);
  const palette = variant?.overrides?.palette || asset.palette;
  const changed = variant ? Object.keys(variant.overrides || {}) : [];
  const selectId = uid('cmp');
  const options = [{ value: 'base', label: t('compare.base') }, ...asset.variants.map((entry) => ({ value: entry.id, label: entry.name }))];
  return h('figure', { class: 'compare-side' },
    h('div', { class: 'inline-field' }, h('label', { for: selectId, text: t(`compare.${sideKey}`) }),
      h('select', { id: selectId, onChange: (event) => { state.compare[sideKey] = event.target.value; renderCanvas(); } }, options.map((option) => h('option', { value: option.value, text: option.label, selected: option.value === which })))),
    h('div', { class: `compare-image is-${state.background}` }, file ? h('img', { src: mediaUrl(file), alt: t('canvas.board_label', { name: variant?.name || asset.name, view: t(`view.${state.view}`) }) }) : h('p', { class: 'muted', text: t('canvas.no_view', { view: t(`view.${state.view}`) }) })),
    h('figcaption', {},
      h('ul', { class: 'swatch-row', 'aria-label': t('appearance.palette') }, palette.map((color) => h('li', { style: { background: color }, title: color }, h('span', { class: 'sr-only', text: color })))),
      variant ? h('p', { class: 'muted', text: changed.length ? t('compare.overrides', { fields: changed.join(', ') }) : t('compare.no_overrides') }) : h('p', { class: 'muted', text: t('compare.base_hint') })));
}

export function candidateTray() {
  if (!state.candidates.length) return null;
  return h('section', { class: 'tray', 'aria-label': t('candidates.title') },
    h('div', { class: 'tray-head' }, h('h3', { text: t('candidates.title') }), h('p', { class: 'muted', text: t('candidates.hint') })),
    h('ul', { class: 'candidates' }, state.candidates.map((candidate) => {
      const file = viewImage(candidate.proposed, state.view) || candidate.proposed.thumbnail;
      const names = (keys) => keys.map((key) => t(`component.${key}`)).join(', ');
      return h('li', { class: 'candidate' },
        h('div', { class: `candidate-image is-${state.background}` }, file ? h('img', { src: mediaUrl(file), alt: t('candidates.alt', { seed: candidate.seed }) }) : icon('image', 28)),
        h('div', { class: 'candidate-body' },
          h('strong', { text: t('candidates.seed', { seed: candidate.seed }) }),
          h('ul', { class: 'swatch-row' }, candidate.proposed.palette.map((color) => h('li', { style: { background: color }, title: color }))),
          h('p', { class: 'muted', text: candidate.changed.length ? t('candidates.changed', { parts: names(candidate.changed) }) : t('candidates.unchanged') }),
          candidate.skipped_locked.length ? h('p', { class: 'muted' }, icon('lock', 14), ` ${t('candidates.kept', { parts: names(candidate.skipped_locked) })}`) : null,
          h('div', { class: 'btn-row' },
            h('button', { class: 'btn btn-primary', type: 'button', onClick: () => run('candidate.review', { id: candidate.id, verdict: 'approve' }) }, t('candidates.approve')),
            candidate.asset_id ? h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => run('candidate.review', { id: candidate.id, verdict: 'promote' }) }, t('candidates.promote')) : null,
            h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('candidate.review', { id: candidate.id, verdict: 'reject' }) }, t('candidates.reject')),
            h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('candidate.review', { id: candidate.id, verdict: 'regenerate' }) }, t('candidates.regenerate')))));
    })));
}

async function loadBefore() {
  const snapshot = state.history.find((entry) => entry.reason === 'save');
  if (!snapshot) { before = { snapshotId: null, manifest: null }; return; }
  if (before.snapshotId === snapshot.id) return;
  before = { snapshotId: snapshot.id, manifest: await api.get(`/assets/${state.asset.id}/history/${snapshot.id}`) };
}

/** Keeps every point's touch target at 44 CSS px, whatever the board's size and zoom. */
function sizeHitAreas(root) {
  const svg = root.querySelector('svg.board');
  if (!svg) return;
  const rect = svg.getBoundingClientRect();
  // The square board is fitted inside the element, so the shorter side sets the scale.
  const pixelsPerUnit = (Math.min(rect.width, rect.height) / BOARD) * camera.zoom;
  if (!(pixelsPerUnit > 0)) return;
  for (const hit of svg.querySelectorAll('.marker-hit')) hit.setAttribute('r', 22 / pixelsPerUnit);
}

let deferred = false;

export function renderCanvas() {
  if (state.mode !== 'assets' || state.shape !== 'board') return;
  if (pointer.dragging) { deferred = true; return; }
  const root = document.getElementById('canvas');
  const focused = document.activeElement?.getAttribute?.('data-key');
  clear(root);
  const asset = state.asset;
  if (!asset) {
    add(root, h('div', { class: 'empty empty-large' },
      h('span', { class: 'empty-icon' }, icon('components', 26)), h('h2', { text: t('empty.canvas') }), h('p', { text: t('empty.canvas_body') }),
      h('button', { class: 'btn btn-primary', type: 'button', onClick: () => run('rail.set', 'library') }, t('empty.canvas_action'))), candidateTray());
    return;
  }
  add(root, toolbar());
  if (state.canvasMode === 'compare') {
    add(root, h('div', { class: 'compare' }, compareSide(asset, state.compare.a, 'a'), compareSide(asset, state.compare.b, 'b')));
  } else {
    add(root, h('div', { class: 'board-wrap' }, board(asset)));
  }
  add(root, candidateTray());
  sizeHitAreas(root);
  if (focused) root.querySelector(`[data-key="${CSS.escape(focused)}"]`)?.focus();
}

export function initCanvas() {
  on(['asset', 'view', 'mode', 'lang', 'candidates', 'shape'], renderCanvas);
  on('status', () => document.getElementById('unsaved-badge')?.replaceWith(unsavedBadge()));
  window.addEventListener('gesture-end', () => { if (deferred) { deferred = false; renderCanvas(); } });
  on('assets', () => { if (state.asset?.attachments.length) renderCanvas(); });
  on('history', async () => { if (state.canvasMode === 'before_after') { await loadBefore(); renderCanvas(); } });
}

export const canvasActions = {
  'view.set': (view) => { state.view = view; emit('view'); },
  'zoom.in': () => zoomAt(camera.zoom * 1.25),
  'zoom.out': () => zoomAt(camera.zoom / 1.25),
  'zoom.fit': () => { Object.assign(camera, { zoom: 1, x: 0, y: 0 }); renderCanvas(); },
  'canvas.mode': async (mode) => {
    state.canvasMode = mode;
    // Comparing the base with itself shows nothing: start with the first variant on the right.
    if (mode === 'compare' && state.compare.a === state.compare.b && state.asset?.variants.length) state.compare = { a: 'base', b: state.asset.variants[0].id };
    if (mode === 'before_after') await loadBefore();
    renderCanvas();
  },
};
