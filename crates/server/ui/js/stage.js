// Stage mode: drag-and-drop planning and deterministic playback preview.
//
// The stage document is edited here; the simulation (every tick's state, warnings and
// the replay digest) always comes from the server's fixed-tick simulator. Playback in
// the browser only decides *when* to show which precomputed tick, so the frame rate of
// the page never changes what a replay contains.

import { h, s, clear, drag, uid, hasFocusWithin, $, add } from './dom.js';
import { icon } from './icons.js';
import { t, tOr } from './i18n.js';
import { api, mediaUrl } from './api.js';
import { state, on, emit, run, stageDoc, editStage, openStage, refreshStages } from './store.js';
import { toast, confirmDialog } from './dialogs.js';
import { spriteUrl } from './studio.js';
import { wardrobe, subjectOf } from './wardrobe.js';
import { setStageInspector } from './library.js';

const GRID = 20;
const RULER = 28;
const ACTIONS = ['move', 'jump', 'wait', 'turn', 'play_animation', 'interact'];
const camera = { x: -RULER - 12, y: -RULER - 12, zoom: 1 };
let gesture = null;
let simSequence = 0;
let simTimer = null;
let clock = { last: 0, carry: 0 };

const clone = (value) => structuredClone(value);
const round1 = (value) => Math.round(value * 10) / 10;
const shortId = () => crypto.randomUUID().slice(0, 8);
const view = (assetId) => state.catalog.find((entry) => entry.asset.id === assetId);
const actors = () => state.stage?.actors || [];
const obstacles = () => state.stage?.obstacles || [];
const findNode = (id) => actors().find((node) => node.id === id) || obstacles().find((node) => node.id === id);
const isObstacle = (id) => obstacles().some((node) => node.id === id);
const trackOf = (actorId) => state.stage.tracks.find((track) => track.actor_id === actorId);
const nodeName = (node) => view(node.asset_id)?.asset.name || t('stage.missing_asset');
const footprint = (node) => view(node.asset_id)?.footprint || { sprite: { x: -40, y: -80, width: 80, height: 80 }, collision: { x: -30, y: -60, width: 60, height: 60 } };
const editable = () => state.tick === 0 && !state.playing;

function selectedAction() {
  const selection = state.actionSelection;
  if (!selection) return null;
  const track = trackOf(selection.actorId);
  const index = track ? track.actions.findIndex((action) => action.id === selection.actionId) : -1;
  return index < 0 ? null : { track, index, action: track.actions[index] };
}

/** Where each action of a track starts and ends, for drawing paths and handles. */
function chain(track) {
  const actor = actors().find((entry) => entry.id === track.actor_id);
  let at = { x: actor.transform.x, y: actor.transform.y };
  return track.actions.map((action) => {
    const start = at;
    const points = action.control_points;
    if (action.type === 'move' && points.length) at = points.at(-1);
    if (action.type === 'jump' && points.length >= 2) at = points[1];
    return { start, end: at };
  });
}

function pathData(action, start) {
  const points = action.control_points;
  if (!points.length) return '';
  const from = `M${start.x} ${start.y}`;
  if (action.type === 'jump') {
    const [apex, end = start] = points;
    return `${from} Q${2 * apex.x - (start.x + end.x) / 2} ${2 * apex.y - (start.y + end.y) / 2} ${end.x} ${end.y}`;
  }
  if (action.path === 'bezier' && points.length >= 3) return `${from} C${points[0].x} ${points[0].y} ${points[1].x} ${points[1].y} ${points[2].x} ${points[2].y}`;
  if (action.path === 'bezier' && points.length === 2) return `${from} Q${points[0].x} ${points[0].y} ${points[1].x} ${points[1].y}`;
  if (action.path === 'line') return `${from} L${points.at(-1).x} ${points.at(-1).y}`;
  return from + points.map((point) => ` L${point.x} ${point.y}`).join('');
}

function snap(point) {
  if (!state.stageView.snap) return { x: round1(point.x), y: round1(point.y) };
  const result = { x: Math.round(point.x / GRID) * GRID, y: Math.round(point.y / GRID) * GRID };
  if (state.stageView.guides) {
    for (const guide of state.guides) if (Math.abs(point[guide.axis] - guide.at) < 10) result[guide.axis] = guide.at;
  }
  return result;
}

function worldPoint(event) {
  const svg = $('#stage-svg');
  return new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.getScreenCTM().inverse());
}

/* ---------- simulation ---------- */

/** Asks the server to simulate the stage as it is right now (also mid-gesture, unsaved). */
function requestSimulation() {
  clearTimeout(simTimer);
  simTimer = setTimeout(async () => {
    const sequence = ++simSequence;
    try {
      const simulation = await api.post('/stages/simulate', state.stage);
      if (sequence !== simSequence) return; // a newer request is on its way
      state.simulation = simulation;
      if (state.tick > simulation.total_ticks) state.tick = simulation.total_ticks;
      emit('sim');
    } catch (error) {
      if (sequence === simSequence) emit('stage-error', { error });
    }
  }, 90);
}

const resolvedOf = (actorId, actionId) => state.simulation?.resolved.find((entry) => entry.actor_id === actorId && entry.action_id === actionId);
const warningsOf = (actorId, actionId) => (state.simulation?.warnings || []).filter((warning) => warning.actor_id === actorId && warning.action_id === actionId);

function poseOf(actor) {
  const frame = !editable() && state.simulation?.frames[state.tick];
  const live = frame && frame.actors.find((entry) => entry.actor_id === actor.id);
  if (!live) return actor.transform;
  // Which way the actor is travelling, read from the tick before: the figure turns to face it.
  const before = state.tick > 0 && state.simulation.frames[state.tick - 1]?.actors.find((entry) => entry.actor_id === actor.id);
  const heading = before ? Math.sign(Math.round((live.x - before.x) * 100)) : 0;
  return { x: live.x, y: live.y, rotation: live.rotation, scale: live.scale, animation: live.animation, airborne: live.airborne, heading };
}

// The figure pose that stands for each clip; walk and run alternate two poses as a cycle.
const CLIP_POSE = { jump: 'cheer', attack: 'point', interact: 'hold' };

/** The picture of an actor or obstacle: drawn live from its figure or model when it has one. */
function spriteHref(asset, variant, pose) {
  const subject = !variant && subjectOf(asset); // a variant keeps its own reference image
  if (subject) {
    let figurePose = null;
    let azimuth = 0;
    if (subject.look) {
      const clip = pose.airborne ? 'jump' : pose.animation;
      const step = Math.floor(state.tick / 7) % 2;
      if (clip === 'walk') figurePose = step ? 'walk' : 'idle';
      else if (clip === 'run') figurePose = step ? 'run' : 'walk';
      else figurePose = CLIP_POSE[clip] || null;
      if (pose.heading) azimuth = pose.heading > 0 ? -55 : 55;
    }
    const url = spriteUrl(subject, wardrobe.catalog, { pose: figurePose, azimuth });
    if (url) return url;
  }
  const front = (image) => image.view === 'front';
  const file = variant?.reference_images.find(front)?.file || asset?.reference_images.find(front)?.file || asset?.thumbnail;
  return file ? mediaUrl(file) : '';
}

/* ---------- scene ---------- */

const transformOf = (pose) => `translate(${pose.x} ${pose.y}) rotate(${pose.rotation}) scale(${pose.scale})`;

function sprite(kind, node) {
  const entry = view(node.asset_id);
  const asset = entry?.asset;
  const box = footprint(node).sprite;
  const variant = asset?.variants.find((candidate) => candidate.id === node.variant_id);
  const selected = state.stageSelection.includes(node.id);
  const pose = kind === 'actor' ? poseOf(node) : node.transform;
  const href = spriteHref(asset, variant, pose);
  const group = s('g', { class: `sprite sprite-${kind}${selected ? ' is-selected' : ''}`, transform: transformOf(pose), 'data-hit': kind, 'data-id': node.id, tabindex: 0, role: 'button', 'aria-pressed': String(selected), 'aria-label': t(kind === 'actor' ? 'stage.actor_label' : 'stage.obstacle_label', { name: nodeName(node), x: Math.round(pose.x), y: Math.round(pose.y) }) });
  add(group, href
    ? s('image', { href, x: box.x, y: box.y, width: box.width, height: box.height })
    : s('g', { class: 'sprite-missing' }, s('rect', { x: box.x, y: box.y, width: box.width, height: box.height, rx: 6 }), s('text', { x: 0, y: box.y + box.height / 2, 'text-anchor': 'middle', text: nodeName(node) })));
  if (kind === 'obstacle') {
    const bounds = node.collision_bounds;
    add(group, s('rect', { class: 'collision', x: bounds.x, y: bounds.y, width: bounds.width, height: bounds.height }));
  }
  if (selected) {
    add(group, s('rect', { class: 'selection-box', x: box.x - 4, y: box.y - 4, width: box.width + 8, height: box.height + 8 }));
    if (state.stageSelection.length === 1 && (editable() || kind === 'obstacle')) {
      add(group, 
        s('line', { class: 'handle-stem', x1: 0, y1: box.y - 4, x2: 0, y2: box.y - 30 }),
        s('g', { 'data-hit': 'rotate', 'data-id': node.id, class: 'handle', transform: `translate(0 ${box.y - 30}) scale(${1 / (camera.zoom * pose.scale)})` }, s('circle', { r: 22, class: 'handle-hit' }), s('circle', { r: 8 }), s('title', { text: t('stage.rotate_handle') })),
        s('g', { 'data-hit': 'scale', 'data-id': node.id, class: 'handle', transform: `translate(${box.x + box.width + 4} ${box.y + box.height + 4}) scale(${1 / (camera.zoom * pose.scale)})` }, s('circle', { r: 22, class: 'handle-hit' }), s('rect', { x: -7, y: -7, width: 14, height: 14 }), s('title', { text: t('stage.scale_handle') })));
    }
  }
  return group;
}

/** Hand slots of every character, shown while an item is dragged so it can be attached. */
function slotHints() {
  const hints = [];
  for (const actor of actors()) {
    const asset = view(actor.asset_id)?.asset;
    if (!asset?.character) continue;
    for (const slot of handSlots(actor)) hints.push(s('g', { class: 'slot-hint', transform: `translate(${slot.x} ${slot.y})` }, s('rect', { x: -9, y: -9, width: 18, height: 18 }), s('text', { x: 14, y: 5, text: tOr(`slot.${slot.id}`, slot.id) })));
  }
  return hints;
}

function handSlots(actor) {
  const asset = view(actor.asset_id)?.asset;
  const box = footprint(actor).sprite;
  return (asset?.character?.hand_slots || []).map((slot) => ({
    id: slot.id,
    x: actor.transform.x + (box.x + slot.position.x * box.width) * actor.transform.scale,
    y: actor.transform.y + (box.y + slot.position.y * box.height) * actor.transform.scale,
  }));
}

function paths() {
  const nodes = [];
  for (const track of state.stage.tracks) {
    if (!actors().some((actor) => actor.id === track.actor_id)) continue;
    const spans = chain(track);
    track.actions.forEach((action, index) => {
      const d = pathData(action, spans[index].start);
      if (!d) return;
      const selected = state.actionSelection?.actionId === action.id && state.actionSelection.actorId === track.actor_id;
      const warned = warningsOf(track.actor_id, action.id).length > 0;
      const data = { 'data-hit': 'path', 'data-actor': track.actor_id, 'data-action': action.id };
      nodes.push(s('g', { class: `plan plan-${action.type}${selected ? ' is-selected' : ''}${warned ? ' has-warning' : ''}` },
        s('path', { d, class: 'plan-hit', ...data }),
        s('path', { d, class: 'plan-line', 'marker-end': `url(#arrow${warned ? '-warning' : selected ? '-selected' : ''})` }),
        warned ? s('text', { class: 'plan-warning', x: spans[index].end.x + 10, y: spans[index].end.y - 10, text: t('stage.warning_mark') }) : null));
    });
  }
  return nodes;
}

function pointHandles() {
  const selection = selectedAction();
  if (!selection || !['move', 'jump'].includes(selection.action.type)) return [];
  const { action, track, index } = selection;
  const start = chain(track)[index].start;
  const points = action.control_points;
  const nodes = [];
  const bezier = action.type === 'move' && action.path === 'bezier';
  if (bezier && points.length >= 3) {
    nodes.push(s('line', { class: 'handle-stem', x1: start.x, y1: start.y, x2: points[0].x, y2: points[0].y }), s('line', { class: 'handle-stem', x1: points[2].x, y1: points[2].y, x2: points[1].x, y2: points[1].y }));
  }
  points.forEach((point, pointIndex) => {
    const last = pointIndex === points.length - 1;
    const role = action.type === 'jump' ? (pointIndex === 0 ? 'apex' : 'end') : bezier && !last ? 'control' : last ? 'end' : 'waypoint';
    const shape = { apex: s('path', { d: 'M0 -10 L10 0 L0 10 L-10 0 Z' }), control: s('rect', { x: -7, y: -7, width: 14, height: 14 }), end: s('circle', { r: 9 }), waypoint: s('circle', { r: 7 }) }[role];
    // Handles keep their on-screen size (and a 44 px touch target) at any zoom.
    nodes.push(s('g', { class: `handle handle-${role}`, transform: `translate(${point.x} ${point.y}) scale(${1 / camera.zoom})`, 'data-hit': 'point', 'data-index': pointIndex, tabindex: 0, role: 'button', 'aria-label': t(`stage.handle_${role}`, { x: Math.round(point.x), y: Math.round(point.y) }) },
      s('circle', { r: 22, class: 'handle-hit' }), shape, s('title', { text: t(`stage.handle_${role}`, { x: Math.round(point.x), y: Math.round(point.y) }) })));
  });
  return nodes;
}

function rulers(stage) {
  const { width, height } = stage.dimensions;
  const ticks = [];
  for (let at = 0; at <= width; at += 100) ticks.push(s('path', { d: `M${at} ${-RULER} V${-RULER + 10}` }), s('text', { x: at + 4, y: -RULER + 20, text: String(at) }));
  for (let at = 0; at <= height; at += 100) ticks.push(s('path', { d: `M${-RULER} ${at} H${-RULER + 10}` }), s('text', { x: -RULER + 2, y: at + 14, text: String(at) }));
  return s('g', { class: 'rulers' },
    s('rect', { x: 0, y: -RULER, width, height: RULER, 'data-hit': 'ruler', 'data-axis': 'x' }, s('title', { text: t('stage.ruler_hint') })),
    s('rect', { x: -RULER, y: 0, width: RULER, height, 'data-hit': 'ruler', 'data-axis': 'y' }, s('title', { text: t('stage.ruler_hint') })),
    ticks);
}

function drawScene() {
  const svg = $('#stage-svg');
  const stage = state.stage;
  if (!svg || !stage) return;
  const focused = document.activeElement?.closest?.('#stage-svg [data-id]')?.getAttribute('data-id');
  const { width, height } = stage.dimensions;
  const rect = svg.getBoundingClientRect();
  svg.setAttribute('viewBox', `${camera.x} ${camera.y} ${Math.max(rect.width, 100) / camera.zoom} ${Math.max(rect.height, 100) / camera.zoom}`);
  clear(svg);
  const checker = s('pattern', { id: 'stage-checker', width: 40, height: 40, patternUnits: 'userSpaceOnUse' }, s('rect', { width: 40, height: 40, fill: '#ffffff' }), s('rect', { width: 20, height: 20, fill: '#e2e8f0' }), s('rect', { x: 20, y: 20, width: 20, height: 20, fill: '#e2e8f0' }));
  const arrow = (id) => s('marker', { id, viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: 'auto-start-reverse', class: id }, s('path', { d: 'M0 0 L10 5 L0 10 Z' }));
  const fill = { light: '#f8fafc', dark: '#0f172a', transparent: '#ffffff', checkerboard: 'url(#stage-checker)' }[stage.background] || 'url(#stage-checker)';
  add(svg, s('defs', {}, checker, arrow('arrow'), arrow('arrow-selected'), arrow('arrow-warning')),
    s('rect', { class: `stage-bg is-${stage.background}`, x: 0, y: 0, width, height, fill, 'data-hit': 'background' }));
  if (state.stageView.grid) {
    const lines = [];
    for (let at = 0; at <= width; at += GRID * 2) lines.push(s('path', { d: `M${at} 0 V${height}`, class: at % 200 === 0 ? 'grid-major' : 'grid-minor' }));
    for (let at = 0; at <= height; at += GRID * 2) lines.push(s('path', { d: `M0 ${at} H${width}`, class: at % 200 === 0 ? 'grid-major' : 'grid-minor' }));
    add(svg, s('g', { class: 'grid', 'aria-hidden': 'true' }, lines));
  }
  if (state.stageView.safe) add(svg, s('rect', { class: 'safe-area', x: width * 0.05, y: height * 0.05, width: width * 0.9, height: height * 0.9 }), s('text', { class: 'safe-label', x: width * 0.05 + 6, y: height * 0.05 + 18, text: t('stage.safe_area') }));
  if (state.stageView.rulers) add(svg, rulers(stage));
  if (state.stageView.guides) {
    add(svg, ...state.guides.map((guide, index) => s('g', { class: 'guide', 'data-hit': 'guide', 'data-index': index },
      guide.axis === 'x' ? s('path', { d: `M${guide.at} ${-RULER} V${height}` }) : s('path', { d: `M${-RULER} ${guide.at} H${width}` }),
      guide.axis === 'x' ? s('path', { class: 'guide-hit', d: `M${guide.at} ${-RULER} V${height}` }) : s('path', { class: 'guide-hit', d: `M${-RULER} ${guide.at} H${width}` }),
      s('title', { text: t('stage.guide_hint', { at: guide.at }) }))));
  }
  const layered = [...obstacles().map((node) => ['obstacle', node]), ...actors().map((node) => ['actor', node])].sort((a, b) => a[1].layer - b[1].layer);
  add(svg, s('g', { class: 'plans' }, paths()), s('g', { class: 'sprites' }, layered.map(([kind, node]) => sprite(kind, node))));
  if (gesture?.showSlots) add(svg, ...slotHints());
  if (gesture?.marquee) { const m = gesture.marquee; add(svg, s('rect', { class: 'marquee', x: Math.min(m.x0, m.x1), y: Math.min(m.y0, m.y1), width: Math.abs(m.x1 - m.x0), height: Math.abs(m.y1 - m.y0) })); }
  add(svg, s('g', { class: 'handles' }, pointHandles()));
  if (focused) svg.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus();
}

/** During playback only the transforms change; nodes (and their images) stay in place. */
function updateSprites() {
  for (const actor of actors()) {
    const node = $(`#stage-svg .sprite-actor[data-id="${CSS.escape(actor.id)}"]`);
    if (node) node.setAttribute('transform', transformOf(poseOf(actor)));
  }
}

/* ---------- pointer controller ---------- */

function select(ids, { additive = false } = {}) {
  state.stageSelection = additive ? [...new Set([...state.stageSelection, ...ids])] : ids;
  if (ids.length && !ids.includes(state.actionSelection?.actorId)) state.actionSelection = null;
  emit('selection');
}

function attachAfterDrop(node) {
  const stage = state.stage;
  const asset = view(node.asset_id)?.asset;
  if (!asset?.item || isObstacle(node.id)) return;
  for (const actor of stage.actors) actor.attachments = actor.attachments.filter((attachment) => attachment.actor_id !== node.id);
  let best = null;
  for (const actor of stage.actors) {
    if (actor.id === node.id || !view(actor.asset_id)?.asset.character) continue;
    for (const slot of handSlots(actor)) {
      const distance = Math.hypot(slot.x - node.transform.x, slot.y - node.transform.y);
      if (distance < 48 && (!best || distance < best.distance)) best = { actor, slot, distance };
    }
  }
  if (!best) return;
  node.transform.x = round1(best.slot.x);
  node.transform.y = round1(best.slot.y);
  best.actor.attachments.push({ actor_id: node.id, slot: best.slot.id, offset: { x: round1(best.slot.x - best.actor.transform.x), y: round1(best.slot.y - best.actor.transform.y) } });
  toast(t('stage.attached', { item: nodeName(node), slot: tOr(`slot.${best.slot.id}`, best.slot.id), actor: nodeName(best.actor) }), 'success');
}

function startGesture(event) {
  const hit = event.target.closest('[data-hit]');
  const kind = hit?.dataset.hit || 'background';
  const origin = worldPoint(event);
  const before = clone(state.stage);
  const base = { before, changed: false };

  if (kind === 'actor' || kind === 'obstacle') {
    const id = hit.dataset.id;
    if (event.shiftKey) { state.stageSelection = state.stageSelection.includes(id) ? state.stageSelection.filter((entry) => entry !== id) : [...state.stageSelection, id]; emit('selection'); }
    else if (!state.stageSelection.includes(id)) select([id]);
    if (kind === 'actor' && !editable()) return { ...base, move() {}, end() { toast(t('stage.stop_to_edit'), 'info'); } };
    const moving = state.stageSelection.map(findNode).filter(Boolean);
    const starts = moving.map((node) => ({ node, x: node.transform.x, y: node.transform.y }));
    const single = moving.length === 1 ? moving[0] : null;
    return {
      ...base,
      showSlots: !!single && !isObstacle(single.id) && !!view(single.asset_id)?.asset.item,
      move(point) {
        const lead = snap({ x: starts[0].x + point.x - origin.x, y: starts[0].y + point.y - origin.y });
        const delta = { x: lead.x - starts[0].x, y: lead.y - starts[0].y };
        // Items carried by a moved actor keep their relative offset.
        for (const entry of starts) { entry.node.transform.x = round1(entry.x + delta.x); entry.node.transform.y = round1(entry.y + delta.y); }
        for (const entry of starts) for (const attachment of entry.node.attachments || []) { const held = findNode(attachment.actor_id); if (held && !moving.includes(held)) { held.transform.x = round1(entry.node.transform.x + attachment.offset.x); held.transform.y = round1(entry.node.transform.y + attachment.offset.y); } }
        this.changed = true;
      },
      end() { if (this.changed && single) attachAfterDrop(single); },
    };
  }
  if (kind === 'rotate' || kind === 'scale') {
    const node = findNode(hit.dataset.id);
    const start = { rotation: node.transform.rotation, scale: node.transform.scale, distance: Math.hypot(origin.x - node.transform.x, origin.y - node.transform.y) || 1 };
    return {
      ...base,
      move(point, moveEvent) {
        if (kind === 'rotate') {
          const degrees = (Math.atan2(point.y - node.transform.y, point.x - node.transform.x) * 180) / Math.PI + 90;
          node.transform.rotation = moveEvent.shiftKey ? Math.round(degrees) : Math.round(degrees / 15) * 15;
        } else {
          node.transform.scale = Math.min(8, Math.max(0.1, Math.round(((start.scale * Math.hypot(point.x - node.transform.x, point.y - node.transform.y)) / start.distance) * 20) / 20));
        }
        this.changed = true;
      },
    };
  }
  if (kind === 'point') {
    const selection = selectedAction();
    const index = Number(hit.dataset.index);
    return { ...base, move(point) { selection.action.control_points[index] = snap(point); this.changed = true; } };
  }
  if (kind === 'path') {
    return { ...base, end() { state.actionSelection = { actorId: hit.dataset.actor, actionId: hit.dataset.action }; state.stageSelection = [hit.dataset.actor]; emit('selection'); } };
  }
  if (kind === 'ruler' || kind === 'guide') {
    let index = Number(hit.dataset.index);
    if (kind === 'ruler') { const axis = hit.dataset.axis; state.guides.push({ axis, at: Math.round(origin[axis] / 10) * 10 }); index = state.guides.length - 1; }
    const guide = state.guides[index];
    return {
      ...base,
      local: true,
      move(point) { guide.at = Math.round(point[guide.axis] / 10) * 10; },
      end() {
        // Dragging a guide off the stage removes it; so does a double-click.
        const limit = guide.axis === 'x' ? state.stage.dimensions.width : state.stage.dimensions.height;
        if (guide.at < 0 || guide.at > limit) state.guides.splice(index, 1);
      },
    };
  }
  // Background: Shift-drag draws a selection marquee, a plain drag pans the stage.
  if (event.shiftKey) {
    return {
      ...base,
      local: true,
      marquee: { x0: origin.x, y0: origin.y, x1: origin.x, y1: origin.y },
      move(point) { this.marquee.x1 = point.x; this.marquee.y1 = point.y; },
      end() {
        const m = this.marquee;
        const inside = (node) => node.transform.x >= Math.min(m.x0, m.x1) && node.transform.x <= Math.max(m.x0, m.x1) && node.transform.y >= Math.min(m.y0, m.y1) && node.transform.y <= Math.max(m.y0, m.y1);
        this.marquee = null;
        select([...actors(), ...obstacles()].filter(inside).map((node) => node.id));
      },
    };
  }
  const startCamera = { ...camera };
  return {
    ...base,
    local: true,
    screen: { x: event.clientX, y: event.clientY },
    move(point, moveEvent) { camera.x = startCamera.x - (moveEvent.clientX - this.screen.x) / camera.zoom; camera.y = startCamera.y - (moveEvent.clientY - this.screen.y) / camera.zoom; },
    end(endEvent, moved) { if (!moved) { state.stageSelection = []; state.actionSelection = null; emit('selection'); } },
  };
}

function bindPointer(svg) {
  svg.addEventListener('pointerdown', (down) => {
    if (down.button > 0 || !state.stage) return;
    gesture = startGesture(down);
    let moved = false;
    svg.setPointerCapture(down.pointerId);
    const move = (event) => {
      if (!moved && Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 4) return;
      moved = true;
      gesture.move?.(worldPoint(event), event);
      drawScene();
      if (gesture.changed) requestSimulation();
    };
    const end = (event) => {
      svg.removeEventListener('pointermove', move);
      svg.removeEventListener('pointerup', end);
      svg.removeEventListener('pointercancel', end);
      const finished = gesture;
      finished.end?.(event, moved);
      gesture = null;
      // The whole gesture is one undo step, however many pointer moves it took.
      if (finished.changed) stageDoc.commit(finished.before);
      else drawScene();
    };
    svg.addEventListener('pointermove', move);
    svg.addEventListener('pointerup', end);
    svg.addEventListener('pointercancel', end);
  });
  svg.addEventListener('wheel', (event) => {
    event.preventDefault();
    const at = worldPoint(event);
    const zoom = Math.min(6, Math.max(0.2, camera.zoom * (event.deltaY < 0 ? 1.1 : 1 / 1.1)));
    camera.x = at.x - ((at.x - camera.x) * camera.zoom) / zoom;
    camera.y = at.y - ((at.y - camera.y) * camera.zoom) / zoom;
    camera.zoom = zoom;
    drawScene();
    updateZoomLabel();
  }, { passive: false });
  svg.addEventListener('dblclick', (event) => {
    const guide = event.target.closest('[data-hit="guide"]');
    if (guide) { state.guides.splice(Number(guide.dataset.index), 1); drawScene(); }
  });
  svg.addEventListener('keydown', (event) => {
    const node = event.target.closest('[data-hit="actor"], [data-hit="obstacle"]');
    if (node && (event.key === 'Enter' || event.key === ' ')) { event.preventDefault(); event.stopPropagation(); select([node.dataset.id], { additive: event.shiftKey }); }
  });
}

function fitCamera() {
  const svg = $('#stage-svg');
  if (!svg || !state.stage) return;
  const rect = svg.getBoundingClientRect();
  const { width, height } = state.stage.dimensions;
  const margin = RULER + 16;
  camera.zoom = Math.min(rect.width / (width + margin * 2), rect.height / (height + margin * 2)) || 1;
  camera.x = -(rect.width / camera.zoom - width) / 2;
  camera.y = -(rect.height / camera.zoom - height) / 2;
  drawScene();
  updateZoomLabel();
}

function updateZoomLabel() {
  const label = $('#stage-zoom');
  if (label) label.textContent = `${Math.round(camera.zoom * 100)}%`;
}

/* ---------- canvas chrome: toolbar, transport, sequence ---------- */

function toggleButton(labelKey, pressed, onClick, iconName) {
  const label = t(labelKey);
  return h('button', { class: `btn ${iconName ? 'btn-icon' : ''} ${pressed ? 'is-on' : 'btn-ghost'}`, type: 'button', 'aria-pressed': String(pressed), 'aria-label': iconName ? label : null, title: iconName ? label : null, onClick }, iconName ? icon(iconName, 18) : label);
}

function toolbar() {
  const backgroundId = uid('bg');
  const viewToggle = (key) => toggleButton(`stage.view_${key}`, state.stageView[key], () => { state.stageView[key] = !state.stageView[key]; renderStageCanvas(); });
  return h('div', { class: 'canvas-toolbar', role: 'toolbar', 'aria-label': t('stage.toolbar') },
    h('div', { class: 'segmented', role: 'group', 'aria-label': t('stage.drop_as') },
      h('span', { class: 'segmented-label', text: t('stage.drop_as') }),
      ['actor', 'obstacle'].map((kind) => toggleButton(`stage.drop_${kind}`, state.dropAs === kind, () => { state.dropAs = kind; renderStageCanvas(); }))),
    h('div', { class: 'segmented', role: 'group', 'aria-label': t('stage.view_options') }, ['grid', 'snap', 'rulers', 'guides', 'safe'].map(viewToggle)),
    h('div', { class: 'segmented', role: 'group', 'aria-label': t('canvas.zoom') },
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('canvas.zoom_out'), title: t('canvas.zoom_out'), onClick: () => run('stage.zoom', 1 / 1.25) }, icon('minus', 18)),
      h('output', { class: 'zoom-value', id: 'stage-zoom', text: `${Math.round(camera.zoom * 100)}%` }),
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('canvas.zoom_in'), title: t('canvas.zoom_in'), onClick: () => run('stage.zoom', 1.25) }, icon('plus', 18)),
      h('button', { class: 'btn btn-icon btn-ghost', type: 'button', 'aria-label': t('canvas.fit'), title: t('canvas.fit'), onClick: fitCamera }, icon('fit', 18))),
    h('div', { class: 'inline-field' }, h('label', { for: backgroundId, text: t('canvas.background') }),
      h('select', { id: backgroundId, onChange: (event) => editStage((stage) => { stage.background = event.target.value; }, { source: 'structure' }) },
        ['light', 'dark', 'transparent', 'checkerboard'].map((value) => h('option', { value, text: t(`background.${value}`), selected: state.stage.background === value })))));
}

function transport() {
  const simulation = state.simulation;
  const total = simulation?.total_ticks || 0;
  const rate = state.stage.tick_rate;
  const button = (name, labelKey, action, options = {}) => h('button', { class: `btn btn-icon ${options.primary ? 'btn-primary' : options.pressed ? 'is-on' : 'btn-ghost'}`, type: 'button', 'aria-label': t(labelKey), title: t(labelKey), 'aria-pressed': options.pressed === undefined ? null : String(options.pressed), onClick: () => run(action) }, icon(name, 18));
  const scrubId = uid('scrub');
  const speedId = uid('speed');
  return h('div', { class: 'transport', role: 'group', 'aria-label': t('stage.transport') },
    button(state.playing ? 'pause' : 'play', state.playing ? 'stage.pause' : 'stage.play', 'stage.play', { primary: true }),
    button('stop', 'stage.stop', 'stage.stop'),
    button('restart', 'stage.restart', 'stage.restart'),
    button('step', 'stage.step', 'stage.step'),
    button('loop', 'stage.loop', 'stage.loop', { pressed: state.loop }),
    h('label', { class: 'sr-only', for: scrubId, text: t('stage.scrub') }),
    h('input', { id: scrubId, class: 'scrub', type: 'range', min: 0, max: total, step: 1, value: state.tick, disabled: total === 0, onInput: (event) => run('stage.seek', Number(event.target.value)) }),
    h('output', { class: 'tick-label', id: 'tick-label', text: t('stage.tick', { tick: state.tick, total, seconds: (state.tick / rate).toFixed(2) }) }),
    h('div', { class: 'inline-field' }, h('label', { for: speedId, text: t('stage.speed') }),
      h('select', { id: speedId, onChange: (event) => { state.speed = Number(event.target.value); } }, [0.25, 0.5, 1, 2, 4].map((speed) => h('option', { value: speed, text: `${speed}×`, selected: state.speed === speed })))),
    h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('stage.reset') }, t('stage.reset')));
}

function sequence() {
  const stage = state.stage;
  const total = Math.max(state.simulation?.total_ticks || 0, 1);
  const tracks = stage.actors.map((actor) => ({ actor, track: trackOf(actor.id) })).filter((entry) => entry.track?.actions.length);
  if (!tracks.length) {
    return h('div', { class: 'sequence sequence-empty' }, h('p', { class: 'muted', text: t(stage.actors.length ? 'stage.sequence_empty' : 'stage.sequence_no_actors') }));
  }
  return h('div', { class: 'sequence', role: 'group', 'aria-label': t('stage.sequence') }, tracks.map(({ actor, track }) => {
    const lane = h('ol', { class: 'lane' }, track.actions.map((action, index) => {
      const resolved = resolvedOf(actor.id, action.id);
      const start = resolved?.start_tick ?? 0;
      const length = resolved ? resolved.end_tick - resolved.start_tick : action.duration_ticks;
      const selected = state.actionSelection?.actionId === action.id && state.actionSelection.actorId === actor.id;
      const warned = warningsOf(actor.id, action.id).length > 0;
      const chip = h('button', { class: `chip-action${selected ? ' is-selected' : ''}${warned ? ' has-warning' : ''}`, type: 'button', 'aria-pressed': String(selected), style: { left: `${(start / total) * 100}%`, width: `${(length / total) * 100}%` }, title: t('stage.chip_title', { action: t(`action.${action.type}`), ticks: action.duration_ticks }), 'aria-label': t('stage.chip_label', { index: index + 1, action: t(`action.${action.type}`), ticks: action.duration_ticks }) },
        icon(action.type, 16), h('span', { text: t(`action.${action.type}`) }), warned ? icon('warn', 14) : null, selected ? icon('check', 14) : null);
      let dropIndex = index;
      let dragged = false;
      drag(chip, {
        move: (event, context, delta) => {
          chip.style.setProperty('transform', `translateX(${delta.x}px)`);
          const centers = [...lane.querySelectorAll('.chip-action')].map((other) => { const rect = other.getBoundingClientRect(); return rect.left + rect.width / 2; });
          dropIndex = centers.filter((center, other) => other !== index && center < event.clientX).length;
        },
        end: (event, context, moved) => {
          dragged = moved;
          chip.style.removeProperty('transform');
          if (moved && dropIndex !== index) run('stage.reorder', { actorId: actor.id, from: index, to: dropIndex });
        },
      });
      chip.addEventListener('click', () => {
        if (dragged) { dragged = false; return; }
        state.actionSelection = { actorId: actor.id, actionId: action.id };
        state.stageSelection = [actor.id];
        emit('selection');
      });
      return h('li', {}, chip);
    }), h('li', { class: 'playhead', 'aria-hidden': 'true', style: { left: `${(state.tick / total) * 100}%` } }));
    return h('div', { class: 'track' },
      h('button', { class: `track-name${state.stageSelection.includes(actor.id) ? ' is-selected' : ''}`, type: 'button', onClick: () => select([actor.id]) }, h('span', { text: nodeName(actor) })),
      lane);
  }));
}

function renderChrome() {
  const root = $('#stage-chrome');
  if (!root || !state.stage) return;
  root.replaceChildren(transport(), sequence());
}

function updatePlayhead() {
  const total = Math.max(state.simulation?.total_ticks || 0, 1);
  for (const head of document.querySelectorAll('#stage-chrome .playhead')) head.style.setProperty('left', `${(state.tick / total) * 100}%`);
  const scrub = $('#stage-chrome .scrub');
  if (scrub) scrub.value = state.tick;
  const label = $('#tick-label');
  if (label) label.textContent = t('stage.tick', { tick: state.tick, total: state.simulation?.total_ticks || 0, seconds: (state.tick / state.stage.tick_rate).toFixed(2) });
}

export function renderStageCanvas() {
  if (state.mode !== 'stage') return;
  const root = clear($('#canvas'));
  if (!state.stage) {
    add(root, h('div', { class: 'empty empty-large' }, h('span', { class: 'empty-icon' }, icon('stage', 26)), h('h2', { text: t('stage.empty') }), h('p', { text: t('stage.empty_body') }),
      h('button', { class: 'btn btn-primary', type: 'button', onClick: () => run('stage.create', t('stage.default_name')) }, t('library.new_stage'))));
    return;
  }
  const svg = s('svg', { id: 'stage-svg', class: 'stage-svg', role: 'application', 'aria-label': t('stage.canvas_label', { name: state.stage.name }) });
  add(root, toolbar(), h('div', { class: 'stage-view' }, svg), h('div', { id: 'stage-chrome', class: 'stage-chrome' }));
  bindPointer(svg);
  drawScene();
  renderChrome();
}

/* ---------- playback ---------- */

function setTick(tick) {
  const total = state.simulation?.total_ticks || 0;
  const wasEditable = editable();
  state.tick = Math.min(total, Math.max(0, tick));
  if (wasEditable !== editable()) { drawScene(); renderChrome(); } else { updateSprites(); updatePlayhead(); }
}

/** Presentation loop. It converts elapsed time into whole ticks; it never interpolates. */
function playbackFrame(now) {
  if (!state.playing) return;
  const total = state.simulation?.total_ticks || 0;
  clock.carry += ((now - clock.last) / 1000) * state.stage.tick_rate * state.speed;
  clock.last = now;
  let tick = state.tick;
  while (clock.carry >= 1) {
    clock.carry -= 1;
    if (tick < total) tick += 1;
    else if (state.loop && total > 0) tick = 0;
    else { state.playing = false; break; }
  }
  if (tick !== state.tick) { state.tick = tick; updateSprites(); updatePlayhead(); }
  if (state.playing) requestAnimationFrame(playbackFrame); else { drawScene(); renderChrome(); }
}

function play() {
  const total = state.simulation?.total_ticks || 0;
  if (!total) { toast(t('stage.nothing_to_play'), 'info'); return; }
  if (state.tick >= total) state.tick = 0;
  state.playing = true;
  clock = { last: performance.now(), carry: 0 };
  drawScene();
  renderChrome();
  requestAnimationFrame(playbackFrame);
}

function pause() {
  state.playing = false;
  drawScene();
  renderChrome();
}

/* ---------- left panel and inspector ---------- */

function field(labelText, control, hint) {
  const id = control.id || (control.id = uid('s'));
  return h('div', { class: 'field' }, h('label', { for: id, text: labelText }), control, hint ? h('p', { class: 'hint', text: hint }) : null);
}

function numberInput(value, onChange, { step = 1, min, max } = {}) {
  const input = h('input', { type: 'number', value, step, min, max, inputmode: 'decimal' });
  input.addEventListener('input', () => { const parsed = Number(input.value); if (input.value !== '' && Number.isFinite(parsed)) onChange(parsed); });
  return input;
}

function selectInput(options, value, onChange, placeholder) {
  const control = h('select', { onChange: () => onChange(control.value) }, placeholder !== undefined ? h('option', { value: '', text: placeholder }) : null, options.map((option) => h('option', { value: option.value, text: option.label, selected: option.value === value })));
  control.value = value ?? '';
  return control;
}

function group(titleKey, children) {
  return h('section', { class: 'group' }, h('div', { class: 'group-head' }, h('h3', { text: t(titleKey) })), children);
}

function paletteChip(type) {
  const chip = h('button', { class: 'palette-chip', type: 'button', 'aria-label': t('stage.add_action', { action: t(`action.${type}`) }) }, icon(type, 20), h('span', { text: t(`action.${type}`) }));
  let ghost = null;
  let dragged = false;
  drag(chip, {
    move: (event) => {
      if (!ghost) { ghost = h('div', { class: 'drag-ghost' }, icon(type, 20), h('span', { text: t(`action.${type}`) })); document.body.append(ghost); }
      ghost.style.setProperty('transform', `translate(${event.clientX + 12}px, ${event.clientY + 12}px)`);
    },
    end: (event, context, moved) => {
      ghost?.remove();
      ghost = null;
      dragged = moved;
      if (moved) run('stage.addAction', { type, clientX: event.clientX, clientY: event.clientY });
    },
  });
  chip.addEventListener('click', () => { if (dragged) { dragged = false; return; } run('stage.addAction', { type }); });
  return chip;
}

export function renderStagePanel() {
  if (state.mode !== 'stage') return;
  const root = $('#panel');
  if (hasFocusWithin(root)) return;
  clear(root);
  add(root, h('h2', { class: 'panel-title', id: 'panel-title', text: t('rail.stage') }));
  const stage = state.stage;
  const stageOptions = state.stages.map((entry) => ({ value: entry.id, label: entry.name }));
  const switcher = stageOptions.length > 1 ? field(t('stage.switch'), selectInput(stageOptions, stage?.id, (id) => run('stage.open', id))) : null;
  if (!stage) { add(root, h('div', { class: 'panel-body' }, switcher, h('p', { class: 'muted', text: t('stage.empty_body') }))); return; }
  const simulation = state.simulation;
  const nameInput = h('input', { type: 'text', value: stage.name, maxlength: 80, autocomplete: 'off', onInput: () => { if (nameInput.value.trim()) editStage((draft) => { draft.name = nameInput.value; }, { coalesce: 'name' }); } });
  const actor = state.stageSelection.map(findNode).find((node) => node && !isObstacle(node.id));
  add(root, h('div', { class: 'panel-body' },
    switcher,
    group('stage.settings', [
      field(t('stage.name'), nameInput),
      h('div', { class: 'field-row' },
        field(t('field.width'), numberInput(stage.dimensions.width, (value) => editStage((draft) => { draft.dimensions.width = value; }, { coalesce: 'w' }), { min: 1, max: 16384 })),
        field(t('field.height'), numberInput(stage.dimensions.height, (value) => editStage((draft) => { draft.dimensions.height = value; }, { coalesce: 'h' }), { min: 1, max: 16384 }))),
      h('div', { class: 'field-row' },
        field(t('stage.tick_rate'), numberInput(stage.tick_rate, (value) => editStage((draft) => { draft.tick_rate = Math.min(240, Math.max(1, Math.round(value))); }, { coalesce: 'rate' }), { min: 1, max: 240 })),
        field(t('generate.seed'), numberInput(stage.seed, (value) => editStage((draft) => { draft.seed = Math.max(0, Math.round(value)); }, { coalesce: 'seed' }), { min: 0 }))),
    ]),
    group('stage.palette', [
      h('p', { class: 'hint', text: actor ? t('stage.palette_hint', { name: nodeName(actor) }) : t('stage.palette_select') }),
      h('div', { class: 'palette' }, ACTIONS.map(paletteChip)),
    ]),
    group('stage.warnings', [
      simulation?.warnings.length
        ? h('ul', { class: 'issues' }, simulation.warnings.map((warning) => {
          const owner = findNode(warning.actor_id);
          const subject = findNode(warning.subject) ? nodeName(findNode(warning.subject)) : warning.subject;
          return h('li', { class: 'issue is-warning' }, icon('warn', 18),
            h('span', { class: 'row-main' }, h('strong', { text: t(`warning.${warning.code}`, { subject }) }), h('span', { class: 'muted', text: owner ? nodeName(owner) : '' })),
            h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => { state.actionSelection = { actorId: warning.actor_id, actionId: warning.action_id }; state.stageSelection = [warning.actor_id]; emit('selection'); } }, t('stage.show')));
        }))
        : h('p', { class: 'muted' }, t('stage.no_warnings')),
    ]),
    group('stage.replay', [
      h('dl', { class: 'facts' },
        h('dt', { text: t('stage.length') }), h('dd', { text: t('stage.length_value', { ticks: simulation?.total_ticks || 0, seconds: ((simulation?.total_ticks || 0) / stage.tick_rate).toFixed(2) }) }),
        h('dt', { text: t('stage.digest') }), h('dd', {}, h('code', { text: simulation?.digest || '-' })),
        h('dt', { text: t('field.version') }), h('dd', { text: String(stage.version) })),
      h('p', { class: 'hint', text: t('stage.digest_hint') }),
    ]),
    group('metadata.danger', [h('button', { class: 'btn btn-danger', type: 'button', onClick: () => run('stage.delete') }, icon('trash', 18), h('span', { text: t('stage.delete') }))])));
}

function actionInspector({ track, index, action }) {
  const actor = actors().find((entry) => entry.id === track.actor_id);
  const rate = state.stage.tick_rate;
  const resolved = resolvedOf(track.actor_id, action.id);
  const change = (mutator, coalesce) => editStage((draft) => { const target = draft.tracks.find((entry) => entry.actor_id === track.actor_id).actions[index]; mutator(target, draft); }, coalesce ? { coalesce: `${action.id}.${coalesce}` } : { source: 'structure' });
  const start = chain(track)[index].start;
  const others = actors().filter((entry) => entry.id !== actor.id).map((entry) => ({ value: `actor:${entry.id}`, label: nodeName(entry) }));
  const targets = [...others, ...obstacles().map((entry) => ({ value: `asset:${entry.asset_id}`, label: t('stage.obstacle_named', { name: nodeName(entry) }) }))];
  const targetValue = action.target_actor_id ? `actor:${action.target_actor_id}` : action.target_asset_id ? `asset:${action.target_asset_id}` : '';
  const setTarget = (value) => change((target) => { target.target_actor_id = value.startsWith('actor:') ? value.slice(6) : null; target.target_asset_id = value.startsWith('asset:') ? value.slice(6) : null; });
  const checkbox = (labelText, checked, onChange) => { const id = uid('cb'); return h('div', { class: 'choice' }, h('input', { type: 'checkbox', id, checked, onChange: (event) => onChange(event.target.checked) }), h('label', { for: id, text: labelText })); };
  const clips = [...new Set([...(view(actor.asset_id)?.asset.character?.allowed_poses || []), ...state.meta.stage.clips])];
  const moving = action.type === 'move' || action.type === 'jump';
  const parts = [
    h('h3', { text: t('stage.action_of', { action: t(`action.${action.type}`), actor: nodeName(actor) }) }),
    warningsOf(track.actor_id, action.id).map((warning) => h('p', { class: 'field-issue is-warning' }, icon('warn', 16), h('span', { text: t(`warning.${warning.code}`, { subject: findNode(warning.subject) ? nodeName(findNode(warning.subject)) : warning.subject }) }))),
    h('div', { class: 'field-row' },
      field(t('stage.duration'), numberInput(action.duration_ticks, (value) => change((target) => { target.duration_ticks = Math.max(0, Math.round(value)); }, 'duration'), { min: 0 }), t('stage.duration_hint', { seconds: (action.duration_ticks / rate).toFixed(2) })),
      field(t('stage.start_tick'), numberInput(action.start_tick, (value) => change((target) => { target.start_tick = Math.max(0, Math.round(value)); }, 'start'), { min: 0 }), t('stage.start_hint'))),
  ];
  if (moving && resolved?.length > 0) {
    const speed = action.duration_ticks > 0 ? Math.round(resolved.length / (action.duration_ticks / rate)) : 0;
    parts.push(field(t('stage.speed_px'), numberInput(speed, (value) => { if (value > 0) change((target) => { target.duration_ticks = Math.max(1, Math.round((resolved.length / value) * rate)); }, 'speed'); }, { min: 1 }), t('stage.speed_hint', { length: Math.round(resolved.length) })));
  }
  if (moving || action.type === 'turn') parts.push(field(t('stage.easing'), selectInput(state.meta.stage.easings.map((value) => ({ value, label: t(`easing.${value}`) })), action.easing, (value) => change((target) => { target.easing = value; }))));
  if (action.type === 'move') {
    parts.push(
      field(t('stage.path'), selectInput(state.meta.stage.paths.map((value) => ({ value, label: t(`path.${value}`) })), action.path, (value) => change((target) => convertPath(target, value, start)))),
      checkbox(t('stage.orient'), action.parameters.orient_to_path, (checked) => change((target) => { target.parameters.orient_to_path = checked; })),
      action.path === 'waypoints' ? h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => change((target) => { const points = target.control_points; const end = points.at(-1); const previous = points.at(-2) || start; points.splice(points.length - 1, 0, { x: round1((previous.x + end.x) / 2), y: round1((previous.y + end.y) / 2 - 40) }); }) }, icon('plus', 18), h('span', { text: t('stage.add_waypoint') })) : null);
  }
  if (action.type === 'jump') {
    parts.push(
      checkbox(t('stage.vertical_jump'), action.control_points.length < 2, (checked) => change((target) => { const apex = target.control_points[0] || { x: start.x, y: start.y - 120 }; target.control_points = checked ? [{ x: start.x, y: apex.y }] : [apex, { x: round1(start.x + 160), y: start.y }]; })),
      field(t('stage.clearance'), numberInput(action.parameters.clearance, (value) => change((target) => { target.parameters.clearance = Math.max(0, value); }, 'clearance'), { min: 0 }), t('stage.clearance_hint')));
  }
  if (action.type === 'play_animation') parts.push(field(t('stage.clip'), selectInput(clips.map((clip) => ({ value: clip, label: tOr(`clip.${clip}`, clip) })), action.parameters.clip, (value) => change((target) => { target.parameters.clip = value; }))));
  if (action.type === 'turn') {
    parts.push(field(t('stage.face_target'), selectInput(others, targetValue, setTarget, t('stage.face_direction'))),
      action.target_actor_id ? null : field(t('stage.degrees'), numberInput(action.parameters.degrees, (value) => change((target) => { target.parameters.degrees = value; }, 'degrees'), { step: 5 })));
  }
  if (action.type === 'interact') {
    parts.push(field(t('stage.interaction'), selectInput(state.meta.stage.interactions.map((value) => ({ value, label: t(`interaction.${value}`) })), action.parameters.interaction, (value) => change((target) => { target.parameters.interaction = value; }))),
      field(t('stage.target'), selectInput(targets, targetValue, setTarget, t('stage.choose_target'))));
  }
  parts.push(h('div', { class: 'btn-row' },
    h('button', { class: 'btn btn-secondary', type: 'button', disabled: index === 0, onClick: () => run('stage.reorder', { actorId: actor.id, from: index, to: index - 1 }) }, t('stage.earlier')),
    h('button', { class: 'btn btn-secondary', type: 'button', disabled: index === track.actions.length - 1, onClick: () => run('stage.reorder', { actorId: actor.id, from: index, to: index + 1 }) }, t('stage.later')),
    h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('stage.remove') }, icon('trash', 18), h('span', { text: t('common.remove') }))));
  return parts;
}

function convertPath(action, kind, start) {
  const points = action.control_points;
  const end = points.at(-1) || { x: start.x + 160, y: start.y };
  const along = (ratio, lift) => ({ x: round1(start.x + (end.x - start.x) * ratio), y: round1(start.y + (end.y - start.y) * ratio - lift) });
  if (kind === 'line') action.control_points = [end];
  else if (kind === 'waypoints') action.control_points = points.length > 1 ? points : [along(0.5, 60), end];
  else action.control_points = points.length >= 3 ? [points[0], points[1], end] : [along(1 / 3, 80), along(2 / 3, 80), end];
  action.path = kind;
}

function nodeInspector(node) {
  const obstacle = isObstacle(node.id);
  const asset = view(node.asset_id)?.asset;
  const change = (mutator, coalesce) => editStage((draft) => mutator([...draft.actors, ...draft.obstacles].find((entry) => entry.id === node.id), draft), coalesce ? { coalesce: `${node.id}.${coalesce}` } : { source: 'structure' });
  const transformField = (key, labelKey, options) => field(t(labelKey), numberInput(node.transform[key], (value) => change((target) => { target.transform[key] = value; }, key), options));
  const holder = actors().find((actor) => actor.attachments.some((attachment) => attachment.actor_id === node.id));
  const track = obstacle ? null : trackOf(node.id);
  const parts = [
    h('h3', { text: t(obstacle ? 'stage.obstacle_named' : 'stage.actor_named', { name: nodeName(node) }) }),
    !obstacle && !editable() ? h('p', { class: 'field-issue is-warning' }, icon('info', 16), h('span', { text: t('stage.stop_to_edit') })) : null,
    h('div', { class: 'field-row' }, transformField('x', 'field.x'), transformField('y', 'field.y')),
    h('div', { class: 'field-row' }, transformField('rotation', 'field.rotation', { step: 5 }), transformField('scale', 'field.scale', { step: 0.05, min: 0.1, max: 8 })),
  ];
  if (obstacle) {
    parts.push(h('div', { class: 'field' }, h('span', { class: 'label', text: t('field.collision_bounds') }),
      h('div', { class: 'field-row' }, ['x', 'y', 'width', 'height'].map((key) => field(t(`field.${key}`), numberInput(node.collision_bounds[key], (value) => change((target) => { target.collision_bounds[key] = value; }, `c${key}`)))))));
  } else {
    if (asset?.variants.length) parts.push(field(t('stage.variant'), selectInput(asset.variants.map((variant) => ({ value: variant.id, label: variant.name })), node.variant_id || '', (value) => change((target) => { target.variant_id = value || null; }), t('compare.base'))));
    if (holder) parts.push(h('p', { class: 'hint' }, t('stage.held_by', { actor: nodeName(holder) }), ' ', h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => editStage((draft) => { for (const actor of draft.actors) actor.attachments = actor.attachments.filter((attachment) => attachment.actor_id !== node.id); }, { source: 'structure' }) }, t('relations.detach'))));
    if (node.attachments.length) parts.push(h('p', { class: 'hint', text: t('stage.holding', { items: node.attachments.map((attachment) => nodeName(findNode(attachment.actor_id) || {})).join(', ') }) }));
    if (track?.actions.length) {
      const otherTracks = state.stage.tracks.filter((entry) => entry.actor_id !== node.id && entry.actions.length).map((entry) => ({ value: entry.actor_id, label: nodeName(findNode(entry.actor_id) || {}) }));
      if (otherTracks.length) parts.push(field(t('stage.start_after'), selectInput(otherTracks, '', (value) => run('stage.startAfter', { actorId: node.id, afterId: value }), t('stage.start_with_stage')), t('stage.start_after_hint')));
    }
  }
  parts.push(h('div', { class: 'btn-row' },
    h('button', { class: 'btn btn-icon btn-secondary', type: 'button', 'aria-label': t('stage.layer_up'), title: t('stage.layer_up'), onClick: () => run('stage.layer', 1) }, icon('up', 18)),
    h('button', { class: 'btn btn-icon btn-secondary', type: 'button', 'aria-label': t('stage.layer_down'), title: t('stage.layer_down'), onClick: () => run('stage.layer', -1) }, icon('down', 18)),
    h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => run('stage.duplicate') }, icon('copy', 18), h('span', { text: t('stage.duplicate') })),
    asset?.item ? h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => run('stage.convert', node.id) }, t(obstacle ? 'stage.make_actor' : 'stage.make_obstacle')) : null,
    h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('stage.remove') }, icon('trash', 18), h('span', { text: t('common.remove') }))));
  return parts;
}

function inspector() {
  if (!state.stage) return h('p', { class: 'muted', text: t('stage.empty_body') });
  const action = selectedAction();
  if (action) return actionInspector(action);
  const nodes = state.stageSelection.map(findNode).filter(Boolean);
  if (nodes.length === 1) return nodeInspector(nodes[0]);
  if (nodes.length > 1) {
    return [h('h3', { text: t('stage.selected_count', { count: nodes.length }) }),
      h('div', { class: 'btn-row' }, h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => run('stage.duplicate') }, icon('copy', 18), h('span', { text: t('stage.duplicate') })), h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('stage.remove') }, icon('trash', 18), h('span', { text: t('common.remove') })))];
  }
  return [h('p', { class: 'muted', text: t('stage.inspector_hint') }), h('ul', { class: 'help' }, ['drop', 'move', 'plan', 'attach', 'multi', 'play'].map((key) => h('li', { text: t(`stage.help_${key}`) })))];
}

/* ---------- actions ---------- */

function dropPoint(payload) {
  const svg = $('#stage-svg');
  const { width, height } = state.stage.dimensions;
  if (payload.clientX !== undefined && svg) {
    const rect = svg.getBoundingClientRect();
    if (payload.clientX < rect.left || payload.clientX > rect.right || payload.clientY < rect.top || payload.clientY > rect.bottom) return null;
    const point = worldPoint({ clientX: payload.clientX, clientY: payload.clientY });
    return snap({ x: Math.min(width, Math.max(0, point.x)), y: Math.min(height, Math.max(0, point.y)) });
  }
  const count = actors().length + obstacles().length;
  return snap({ x: width * 0.25 + (count % 6) * 100, y: height * 0.7 });
}

function nodeAt(point) {
  const inside = (node) => { const box = footprint(node).sprite; const scale = node.transform.scale; return point.x >= node.transform.x + box.x * scale && point.x <= node.transform.x + (box.x + box.width) * scale && point.y >= node.transform.y + box.y * scale && point.y <= node.transform.y + (box.y + box.height) * scale; };
  return [...actors(), ...obstacles()].sort((a, b) => b.layer - a.layer).find(inside);
}

function newAction(type, actor, point) {
  const rate = state.stage.tick_rate;
  const track = trackOf(actor.id);
  const start = track ? (chain(track).at(-1)?.end || actor.transform) : actor.transform;
  const from = { x: start.x, y: start.y };
  const target = point || { x: round1(from.x + 200), y: from.y };
  const distance = Math.hypot(target.x - from.x, target.y - from.y);
  const action = { id: shortId(), type, start_tick: 0, duration_ticks: rate, path: 'line', control_points: [], easing: 'linear', target_actor_id: null, target_asset_id: null, parameters: { clip: '', degrees: 0, interaction: '', clearance: 0, orient_to_path: false } };
  if (type === 'move') {
    action.control_points = [target];
    action.duration_ticks = Math.max(1, Math.round((distance / 160) * rate));
    action.easing = 'ease_in_out';
  } else if (type === 'jump') {
    // Dropped on the actor itself: a jump straight up. Anywhere else: an arc to that point.
    const vertical = distance < 30;
    const lift = Math.max(90, distance * 0.45);
    action.control_points = vertical ? [{ x: from.x, y: round1(from.y - 140) }] : [{ x: round1((from.x + target.x) / 2), y: round1(Math.min(from.y, target.y) - lift) }, target];
    action.duration_ticks = Math.max(1, Math.round(rate * 0.8));
    action.parameters.clearance = 12;
  } else if (type === 'turn') {
    const other = point && nodeAt(point);
    if (other && other.id !== actor.id && !isObstacle(other.id)) action.target_actor_id = other.id;
    else action.parameters.degrees = point ? Math.round((Math.atan2(target.y - from.y, target.x - from.x) * 180) / Math.PI) : 180;
    action.duration_ticks = Math.max(1, Math.round(rate * 0.3));
  } else if (type === 'play_animation') {
    action.parameters.clip = view(actor.asset_id)?.asset.character?.allowed_poses.find((pose) => pose !== 'idle') || 'idle';
  } else if (type === 'interact') {
    const other = point && nodeAt(point);
    if (other && other.id !== actor.id) {
      if (isObstacle(other.id)) { action.target_asset_id = other.asset_id; action.parameters.interaction = 'use'; }
      else { action.target_actor_id = other.id; action.parameters.interaction = view(other.asset_id)?.asset.item ? 'pick_up' : 'use'; }
    } else action.parameters.interaction = 'use';
    action.duration_ticks = Math.max(1, Math.round(rate * 0.5));
  }
  return action;
}

function removeNodes(draft, ids) {
  draft.actors = draft.actors.filter((actor) => !ids.includes(actor.id));
  draft.obstacles = draft.obstacles.filter((obstacle) => !ids.includes(obstacle.id));
  draft.tracks = draft.tracks.filter((track) => !ids.includes(track.actor_id));
  for (const actor of draft.actors) actor.attachments = actor.attachments.filter((attachment) => !ids.includes(attachment.actor_id));
  for (const track of draft.tracks) for (const action of track.actions) if (ids.includes(action.target_actor_id)) action.target_actor_id = null;
}

export function stageActions({ guarded, showExport, reportBlocked }) {
  return {
    'stage.open': (id) => guarded(async () => { await openStage(id); if (state.mode !== 'stage') await run('mode.set', 'stage'); else emit('mode'); requestAnimationFrame(fitCamera); }),
    'stage.create': (name) => guarded(async () => {
      const created = await api.post('/stages', { name });
      await refreshStages();
      await run('stage.open', created.stage.id);
      toast(t('toast.stage_created', { name: created.stage.name }), 'success');
    }),
    'stage.delete': () => guarded(async () => {
      const stage = state.stage;
      if (!stage || !(await confirmDialog({ title: t('delete.title', { name: stage.name }), body: t('stage.delete_body'), confirmLabel: t('delete.confirm'), danger: true }))) return;
      await stageDoc.flush();
      await api.delete(`/stages/${stage.id}`);
      stageDoc.load(null);
      state.simulation = null;
      await refreshStages();
      if (state.stages.length) await run('stage.open', state.stages[0].id); else emit('mode');
    }),
    'stage.drop': (payload) => {
      if (state.mode !== 'stage') return;
      if (!state.stage) { toast(t('stage.empty_body'), 'info'); return; }
      const entry = view(payload.assetId);
      const point = dropPoint(payload);
      if (!entry || !point) return;
      const asObstacle = !!entry.asset.item && state.dropAs === 'obstacle';
      const id = shortId();
      editStage((draft) => {
        const layer = Math.max(0, ...draft.actors.map((node) => node.layer), ...draft.obstacles.map((node) => node.layer)) + 1;
        const node = { id, asset_id: entry.asset.id, asset_version: entry.asset.version, transform: { x: point.x, y: point.y, rotation: 0, scale: 1 }, layer };
        if (asObstacle) draft.obstacles.push({ ...node, collision_bounds: { ...entry.footprint.collision } });
        else draft.actors.push({ ...node, variant_id: null, attachments: [] });
      }, { source: 'structure' });
      state.tick = 0;
      select([id]);
    },
    'stage.addAction': ({ type, clientX, clientY }) => {
      const actor = state.stageSelection.map(findNode).find((node) => node && !isObstacle(node.id));
      if (!actor) { toast(t('stage.palette_select'), 'info'); return; }
      const point = clientX === undefined ? null : dropPoint({ clientX, clientY });
      if (clientX !== undefined && !point) return;
      const action = newAction(type, actor, point);
      editStage((draft) => {
        let track = draft.tracks.find((entry) => entry.actor_id === actor.id);
        if (!track) { track = { actor_id: actor.id, actions: [] }; draft.tracks.push(track); }
        track.actions.push(action);
      }, { source: 'structure' });
      state.actionSelection = { actorId: actor.id, actionId: action.id };
      emit('selection');
    },
    'stage.reorder': ({ actorId, from, to }) => editStage((draft) => {
      const actions = draft.tracks.find((track) => track.actor_id === actorId).actions;
      const [moved] = actions.splice(from, 1);
      moved.start_tick = 0; // a reordered action follows its new predecessor
      actions.splice(to, 0, moved);
    }, { source: 'structure' }),
    'stage.startAfter': ({ actorId, afterId }) => {
      const other = afterId && state.stage.tracks.find((track) => track.actor_id === afterId);
      const end = other ? Math.max(0, ...other.actions.map((action) => resolvedOf(afterId, action.id)?.end_tick || 0)) : 0;
      editStage((draft) => { draft.tracks.find((track) => track.actor_id === actorId).actions[0].start_tick = end; }, { source: 'structure' });
    },
    'stage.remove': () => {
      const action = selectedAction();
      if (action) {
        editStage((draft) => { const track = draft.tracks.find((entry) => entry.actor_id === action.track.actor_id); track.actions.splice(action.index, 1); }, { source: 'structure' });
        state.actionSelection = null;
      } else if (state.stageSelection.length) {
        const ids = [...state.stageSelection];
        editStage((draft) => removeNodes(draft, ids), { source: 'structure' });
        state.stageSelection = [];
      }
      emit('selection');
    },
    'stage.duplicate': () => {
      const ids = [...state.stageSelection];
      if (!ids.length) return;
      const copies = [];
      editStage((draft) => {
        for (const id of ids) {
          const list = draft.obstacles.some((node) => node.id === id) ? draft.obstacles : draft.actors;
          const source = list.find((node) => node.id === id);
          const copy = { ...clone(source), id: shortId(), layer: source.layer + 1 };
          copy.transform.x += 40;
          copy.transform.y += 40;
          if (copy.attachments) copy.attachments = [];
          list.push(copy);
          copies.push(copy.id);
          const track = draft.tracks.find((entry) => entry.actor_id === id);
          if (track) draft.tracks.push({ actor_id: copy.id, actions: track.actions.map((action) => ({ ...clone(action), id: shortId() })) });
        }
      }, { source: 'structure' });
      select(copies);
    },
    'stage.layer': (direction) => editStage((draft) => {
      for (const id of state.stageSelection) { const node = [...draft.actors, ...draft.obstacles].find((entry) => entry.id === id); if (node) node.layer = Math.max(0, node.layer + direction); }
    }, { source: 'structure' }),
    'stage.convert': (id) => editStage((draft) => {
      const obstacle = draft.obstacles.find((node) => node.id === id);
      if (obstacle) {
        draft.obstacles = draft.obstacles.filter((node) => node.id !== id);
        draft.actors.push({ id, asset_id: obstacle.asset_id, asset_version: obstacle.asset_version, variant_id: null, transform: obstacle.transform, layer: obstacle.layer, attachments: [] });
      } else {
        const actor = draft.actors.find((node) => node.id === id);
        removeNodes(draft, [id]);
        draft.obstacles.push({ id, asset_id: actor.asset_id, asset_version: actor.asset_version, transform: actor.transform, layer: actor.layer, collision_bounds: { ...footprint(actor).collision } });
      }
    }, { source: 'structure' }),
    'stage.zoom': (factor) => {
      const svg = $('#stage-svg');
      const rect = svg.getBoundingClientRect();
      const centre = { x: camera.x + rect.width / camera.zoom / 2, y: camera.y + rect.height / camera.zoom / 2 };
      camera.zoom = Math.min(6, Math.max(0.2, camera.zoom * factor));
      camera.x = centre.x - rect.width / camera.zoom / 2;
      camera.y = centre.y - rect.height / camera.zoom / 2;
      drawScene();
      updateZoomLabel();
    },
    'stage.play': () => (state.playing ? pause() : play()),
    'stage.stop': () => { state.playing = false; state.tick = 0; drawScene(); renderChrome(); },
    'stage.restart': () => { state.tick = 0; play(); },
    'stage.step': () => { state.playing = false; setTick(state.tick + 1); renderChrome(); drawScene(); },
    'stage.loop': () => { state.loop = !state.loop; renderChrome(); },
    'stage.seek': (tick) => { state.playing = false; setTick(tick); },
    'stage.reset': () => { state.playing = false; state.tick = 0; state.stageSelection = []; state.actionSelection = null; emit('selection'); fitCamera(); renderChrome(); },
    'stage.save': () => guarded(async () => {
      if (!state.stage) return;
      await stageDoc.flush();
      const result = await api.post(`/stages/${state.stage.id}/save`);
      stageDoc.value.version = result.stage.version;
      stageDoc.value.final_state = result.stage.final_state;
      state.simulation = result.simulation;
      state.unsaved = false;
      await refreshStages();
      emit('stage', { source: 'server' });
      emit('sim');
      toast(t('toast.saved', { version: result.stage.version }), 'success');
    }),
    'stage.validate': () => {
      const count = state.simulation?.warnings.length || 0;
      toast(count ? t('stage.warning_count', { count }) : t('stage.no_warnings'), count ? 'error' : 'success');
    },
    'stage.export': () => guarded(async () => {
      if (!state.stage) return;
      await stageDoc.flush();
      try { await showExport(await api.post(`/stages/${state.stage.id}/export`)); } catch (error) { if (!reportBlocked(error)) throw error; }
    }),
    'stage.key': (event) => {
      if (!state.stage) return;
      const mod = event.metaKey || event.ctrlKey;
      const arrows = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
      if (event.key === ' ') { event.preventDefault(); run('stage.play'); }
      else if (event.key === '.') run('stage.step');
      else if (event.key === 'Escape') { state.stageSelection = []; state.actionSelection = null; emit('selection'); }
      else if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); run('stage.remove'); }
      else if (mod && event.key.toLowerCase() === 'd') { event.preventDefault(); run('stage.duplicate'); }
      else if (event.key === ']') run('stage.layer', 1);
      else if (event.key === '[') run('stage.layer', -1);
      else if (arrows && state.stageSelection.length) {
        event.preventDefault();
        if (state.stageSelection.some((id) => !isObstacle(id)) && !editable()) { toast(t('stage.stop_to_edit'), 'info'); return; }
        const step = event.shiftKey ? 10 : 1;
        const ids = [...state.stageSelection];
        editStage((draft) => { for (const node of [...draft.actors, ...draft.obstacles]) if (ids.includes(node.id)) { node.transform.x = round1(node.transform.x + arrows[0] * step); node.transform.y = round1(node.transform.y + arrows[1] * step); } }, { coalesce: `nudge.${ids.join(',')}` });
      }
    },
  };
}

export function initStage() {
  setStageInspector(inspector);
  on('mode', () => { if (state.mode === 'stage') { renderStageCanvas(); renderStagePanel(); requestAnimationFrame(fitCamera); } else { state.playing = false; } });
  on('lang', () => { renderStageCanvas(); renderStagePanel(); });
  on('stage', ({ source }) => {
    if (state.mode !== 'stage') return;
    if (source === 'load') { renderStageCanvas(); renderStagePanel(); return; }
    drawScene();
    renderChrome();
    if (source !== 'edit') renderStagePanel();
    if (source !== 'server') requestSimulation();
  });
  on('sim', () => { if (state.mode !== 'stage' || gesture) return; drawScene(); renderChrome(); renderStagePanel(); });
  on('selection', () => { if (state.mode !== 'stage') return; drawScene(); renderChrome(); renderStagePanel(); });
  on('assets', () => { if (state.mode === 'stage') drawScene(); });
  on('stages', renderStagePanel);
  on('stage-error', ({ error }) => toast(error.message, 'error'));
  // The stage is fitted to its container, so a resized window gets a fresh fit.
  window.addEventListener('resize', () => { if (state.mode === 'stage') fitCamera(); });
}
