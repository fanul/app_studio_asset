// The four panels that dress and pose the figure: the library (with "make from
// words"), what it wears, how it moves, and its face. Every choice is one click on a
// tile and reaches the manifest through the same undoable edit as any form field.

import { h, uid } from './dom.js';
import { icon } from './icons.js';
import { t, language } from './i18n.js';
import { api, mediaUrl } from './api.js';
import { state, emit, run, edit, refreshLibrary } from './store.js';
import { thumbnail, modelThumbnail } from './studio.js';
import { play } from './sound.js';
import { toast } from './dialogs.js';

export const wardrobe = { catalog: null };

export async function loadCatalog() {
  wardrobe.catalog = await api.get('/wardrobe');
}

/** A catalogue entry's name in the current language. */
export const nameOf = (entry) => entry?.name?.[language()] || entry?.name?.en || entry?.id || '';

export function defaultLook() {
  const { default: base, version } = wardrobe.catalog;
  return {
    catalog_version: version, skin: base.skin, hair: base.hair ? { part: base.hair, colors: [] } : null, expression: base.expression,
    wear: Object.fromEntries(Object.entries(base.wear).map(([slot, part]) => [slot, { part, colors: [] }])), pose: base.pose, motion: '',
  };
}

/** The look of a character asset; older characters without one show the default figure. */
export const lookOf = (asset) => (asset?.type === 'character' ? asset.character?.look || defaultLook() : null);

/** The item models a character carries: its attachments whose item has a 3D shape. */
export function heldOf(asset) {
  return (asset?.attachments || []).flatMap((attachment) => {
    const item = state.catalog.find((view) => view.asset.id === attachment.item_asset_id)?.asset;
    return item?.model ? [{ slot: attachment.slot, model: item.model, scale: attachment.offset?.scale || 1, hangs: item.item?.category === 'bag' }] : [];
  });
}

/** What the 3D stage draws for an asset: a figure, a model, or nothing (null). */
export function subjectOf(asset) {
  if (!asset) return null;
  if (asset.type === 'character') return { look: lookOf(asset), held: heldOf(asset) };
  return asset.model?.pieces?.length ? { model: asset.model } : null;
}

/** Edits the active character's look as one undo step. */
export function editLook(mutator, options = {}) {
  edit((asset) => {
    asset.character.look ||= defaultLook();
    mutator(asset.character.look);
    // While a colour is being dragged the panel must stay as it is, or the picker closes.
  }, { source: options.coalesce ? 'edit' : 'structure', ...options });
}

const isLocked = (key) => !!state.asset?.locks.includes(key);
const partOf = (id) => wardrobe.catalog.parts.find((part) => part.id === id);
const HEX = /^#[0-9a-fA-F]{6}$/;

/* ---------- shared pieces ---------- */

function lockButton(key) {
  const locked = isLocked(key);
  const label = t(locked ? 'look.locked' : 'look.unlocked', { name: t(`component.${key}`) });
  return h('button', { class: `btn btn-icon ${locked ? 'is-on' : 'btn-ghost'}`, type: 'button', 'aria-pressed': String(locked), 'aria-label': label, title: label, onClick: () => run('asset.toggleLock', key) }, icon(locked ? 'lock' : 'unlock', 18));
}

function heading(titleKey, lock) {
  return h('div', { class: 'panel-head' }, h('h2', { class: 'panel-title', id: 'panel-title', text: t(titleKey) }), lock ? lockButton(lock) : null);
}

function tile({ id, name, picked = false, art, meta = null, onPick, badge = null }) {
  return h('li', {}, h('button', { class: `tile${picked ? ' is-picked' : ''}`, type: 'button', 'aria-pressed': String(picked), dataset: { tile: id }, onClick: onPick },
    h('span', { class: 'tile-art' }, art),
    h('span', { class: 'tile-name', text: name }),
    meta ? h('span', { class: 'tile-meta', text: meta }) : null,
    badge,
    picked ? h('span', { class: 'tile-check' }, icon('check', 14), h('span', { class: 'sr-only', text: t('common.selected') })) : null));
}

const emptyArt = () => h('span', { class: 'tile-none' }, icon('none', 34));
const tiles = (label, children) => h('ul', { class: 'tiles', 'aria-label': label }, children);

function segmented(label, options, value, onChange) {
  return h('div', { class: 'seg', role: 'group', 'aria-label': label }, options.map((option) => h('button', { class: 'seg-item', type: 'button', 'aria-pressed': String(option.value === value), onClick: () => onChange(option.value) }, option.label)));
}

function searchBox(value, placeholderKey, onInput) {
  const id = uid('search');
  return h('div', { class: 'search' }, h('label', { class: 'sr-only', for: id, text: t(placeholderKey) }), icon('search', 18),
    h('input', { id, type: 'search', value, placeholder: t(placeholderKey), autocomplete: 'off', dataset: { search: 'true' }, onInput: (event) => onInput(event.target.value) }));
}

/** A free colour picker; `onPick(value, dragging)` fires while the colour is being dragged. */
function colorPicker(current, onPick) {
  const picker = h('input', { type: 'color', class: 'swatch-custom', value: HEX.test(current) ? current : '#888888', 'aria-label': t('look.custom_color'), title: t('look.custom_color'), onInput: () => onPick(picker.value.toUpperCase(), true) });
  return picker;
}

/** A grid of colour buttons, optionally ending in the free colour picker. */
function swatches(label, colors, current, onPick, { picker = true } = {}) {
  return h('div', { class: 'swatch-grid', role: 'group', 'aria-label': label },
    colors.map((color) => {
      const picked = color.toUpperCase() === (current || '').toUpperCase();
      return h('button', { class: `swatch${picked ? ' is-picked' : ''}`, type: 'button', style: { '--swatch': color }, 'aria-pressed': String(picked), 'aria-label': t('look.use_color', { color }), title: color, onClick: () => onPick(color, false) }, picked ? icon('check', 14) : null);
    }),
    picker ? colorPicker(current, onPick) : null);
}

const needsCharacter = () => h('div', { class: 'empty' }, h('span', { class: 'empty-icon' }, icon('person', 22)), h('h3', { text: t('look.no_character') }), h('p', { text: t('look.no_character_body') }),
  h('button', { class: 'btn btn-primary', type: 'button', onClick: () => run('character.new') }, icon('plus', 18), h('span', { text: t('library.new_character') })));

/* ---------- library ---------- */

const TYPE_ICON = { character: 'person', item: 'components', prop: 'components', outfit: 'shirt', accessory: 'glasses', pose: 'pose', animation: 'play_animation', effect: 'generate', environment: 'image' };

export function assetArt(asset) {
  const subject = subjectOf(asset);
  if (subject?.look) return thumbnail(subject.look, wardrobe.catalog, { frame: 'body', held: subject.held });
  if (subject?.model) return modelThumbnail(subject.model);
  const file = asset.thumbnail || asset.reference_images[0]?.file;
  return file ? h('img', { src: mediaUrl(file), alt: '', loading: 'lazy', draggable: 'false' }) : h('span', { class: 'tile-none' }, icon(TYPE_ICON[asset.type] || 'components', 30));
}

function composeBox() {
  const id = uid('words');
  const input = h('input', { id, type: 'text', value: state.compose.text, placeholder: t('compose.placeholder'), autocomplete: 'off', maxlength: 200, enterkeyhint: 'go', onInput: () => { state.compose.text = input.value; } });
  const submit = (event) => { event.preventDefault(); run('look.compose', input.value); };
  const result = state.compose.result;
  return h('form', { class: 'compose', onSubmit: submit },
    h('label', { class: 'compose-title', for: id, text: t('compose.title') }),
    h('div', { class: 'compose-row' }, input, h('button', { class: 'btn btn-primary', type: 'submit' }, t('compose.action'))),
    h('p', { class: 'compose-result', role: 'status' }, result ? h('span', { text: result }) : h('span', { class: 'compose-hint', text: t('compose.hint') })),
    state.compose.missed ? h('button', { class: 'btn btn-light btn-wide', type: 'button', onClick: () => run('recipe.open', state.compose.text) }, icon('generate', 18), h('span', { text: t('recipe.ask') })) : null);
}

let searchTimer = null;

function libraryTiles() {
  if (state.libraryState === 'loading') return h('p', { class: 'muted', text: t('library.loading') });
  if (state.libraryState === 'error') return h('div', { class: 'empty', role: 'alert' }, h('h3', { text: t('library.error') }), h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => refreshLibrary() }, t('common.retry')));
  if (state.filter.tab === 'variants') {
    const entries = state.assets.flatMap((view) => view.asset.variants.map((variant) => ({ asset: view.asset, variant })));
    if (!entries.length) return h('div', { class: 'empty' }, h('h3', { text: t('library.no_variants') }), h('p', { text: t('library.no_variants_body') }));
    return tiles(t('library.tab_variants'), entries.map(({ asset, variant }) => tile({ id: variant.id, name: variant.name, meta: asset.name, art: assetArt(asset), onPick: () => run('variant.open', { assetId: asset.id, variantId: variant.id }) })));
  }
  if (!state.assets.length) {
    const filtered = state.filter.q || state.filter.type || state.filter.tab !== 'all';
    return h('div', { class: 'empty' }, h('h3', { text: t(filtered ? 'library.no_results' : 'library.empty') }), h('p', { text: t(filtered ? 'library.no_results_body' : 'library.empty_body') }),
      filtered ? h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => run('library.clear') }, t('library.clear')) : null);
  }
  return tiles(t('library.title'), state.assets.map(({ asset }) => tile({
    id: asset.id, name: asset.name, picked: state.asset?.id === asset.id, art: assetArt(asset),
    meta: asset.type === 'character' ? null : t(`type.${asset.type}`),
    badge: asset.template ? h('span', { class: 'tile-badge', text: t('library.template_badge') }) : null,
    onPick: () => run('library.pick', asset),
  })));
}

export function libraryTab(extras) {
  const types = [{ value: '', label: t('library.any_type') }, ...state.meta.asset_types.map((entry) => ({ value: entry.type, label: t(`type.${entry.type}`) }))];
  const typeSelect = h('select', { 'aria-label': t('field.type'), onChange: () => { state.filter.type = typeSelect.value; refreshLibrary(); } }, types.map((option) => h('option', { value: option.value, text: option.label, selected: option.value === state.filter.type })));
  const tabs = ['all', 'saved', 'templates', 'variants'].map((tab) => ({ value: tab, label: t(`library.tab_${tab}`) }));
  return [
    h('h2', { class: 'sr-only', id: 'panel-title', text: t('rail.library') }),
    composeBox(),
    h('div', { class: 'search-row' },
      searchBox(state.filter.q, 'library.search', (value) => { state.filter.q = value; clearTimeout(searchTimer); searchTimer = setTimeout(refreshLibrary, 180); }),
      typeSelect),
    segmented(t('library.tabs'), tabs, state.filter.tab, (tab) => { state.filter.tab = tab; play('tab'); refreshLibrary(); }),
    h('div', { class: 'library-results' }, libraryTiles()),
    h('button', { class: 'btn btn-secondary btn-wide', type: 'button', onClick: () => run('character.new') }, icon('plus', 18), h('span', { text: t('library.new_character') })),
    extras(),
  ];
}

/* ---------- wear ---------- */

const SLOT_ICON = { top: 'shirt', outer: 'jacket', bottom: 'trousers', shoes: 'shoe', hat: 'hat', glasses: 'glasses', mask: 'mask', bag: 'bag', neck: 'tie', prop: 'interact' };

function partArt(part) {
  const look = { skin: '', hair: null, expression: 'neutral', pose: part.slot === 'prop' ? 'hold' : 'idle', motion: '', wear: { [part.slot]: { part: part.id, colors: [] } } };
  const kind = part.params?.kind;
  const frame = part.slot === 'prop' ? (['umbrella', 'balloon', 'hoe'].includes(kind) ? 'tall' : 'hand') : part.slot === 'bag' && ['backpack', 'delivery'].includes(kind) ? 'back' : part.slot;
  return thumbnail(look, wardrobe.catalog, { frame, ghost: true });
}

function wearPart(part) {
  play('pick');
  state.slot = part.slot;
  state.colorIndex = 0;
  editLook((look) => {
    look.wear[part.slot] = { part: part.id, colors: [] };
    // A thing in the hand is easier to see with the arm up.
    if (part.slot === 'prop' && look.pose === 'idle') look.pose = 'hold';
  });
}

function colorEditor(slot, entry, part) {
  const colors = part.colors.map((fallback, index) => entry.colors[index] || fallback);
  const active = Math.min(state.colorIndex, colors.length - 1);
  const setColor = (value, dragging) => editLook((look) => {
    const worn = look.wear[slot];
    const next = part.colors.map((fallback, index) => worn.colors[index] || fallback);
    next[active] = value;
    worn.colors = next;
  }, { coalesce: dragging ? `color.${slot}.${active}` : null });
  return h('section', { class: 'detail', 'aria-label': t('look.colors_of', { name: nameOf(part) }) },
    h('div', { class: 'detail-head' }, h('h3', { text: nameOf(part) }),
      h('button', { class: 'btn btn-ghost btn-small', type: 'button', disabled: !entry.colors.length, onClick: () => editLook((look) => { look.wear[slot].colors = []; }) }, t('look.original_colors'))),
    h('div', { class: 'color-slots', role: 'group', 'aria-label': t('look.color_slot') }, colors.map((color, index) => h('button', {
      class: `color-slot${index === active ? ' is-picked' : ''}`, type: 'button', style: { '--swatch': color }, 'aria-pressed': String(index === active),
      'aria-label': t(index ? 'look.color_accent' : 'look.color_main', { color }), title: t(index ? 'look.color_accent' : 'look.color_main', { color }),
      onClick: () => { state.colorIndex = index; emit('panel'); },
    }, index === active ? icon('check', 16) : null)), colorPicker(colors[active], setColor)),
    swatches(t('look.palette'), wardrobe.catalog.swatches, colors[active], setColor, { picker: false }));
}

export function wearTab() {
  if (!lookOf(state.asset)) return needsCharacter();
  const look = lookOf(state.asset);
  const catalog = wardrobe.catalog;
  const query = state.partQuery.trim().toLowerCase();
  const slotName = (id) => nameOf(catalog.slots.find((slot) => slot.id === id));
  const matches = (part) => [part.name.id, part.name.en, ...part.tags, slotName(part.slot)].some((text) => text.toLowerCase().includes(query));
  const parts = query ? catalog.parts.filter(matches) : catalog.parts.filter((part) => part.slot === state.slot);
  const worn = look.wear[state.slot];
  const wornPart = worn && partOf(worn.part);

  const slotButtons = h('ul', { class: 'slots', 'aria-label': t('look.slots') }, catalog.slots.map((slot) => h('li', {}, h('button', {
    class: 'slot', type: 'button', 'aria-pressed': String(!query && slot.id === state.slot), onClick: () => { state.slot = slot.id; state.partQuery = ''; state.colorIndex = 0; play('tab'); emit('panel'); },
  }, icon(SLOT_ICON[slot.id] || 'components', 22), h('span', { text: nameOf(slot) }), look.wear[slot.id] ? h('span', { class: 'slot-dot' }, h('span', { class: 'sr-only', text: t('look.slot_filled') })) : null))));

  const none = query ? null : tile({ id: `none-${state.slot}`, name: t('look.none'), picked: !worn, art: emptyArt(), onPick: () => { play('pick'); editLook((draft) => { delete draft.wear[state.slot]; }); } });
  const grid = parts.length || none
    ? tiles(query ? t('look.search_results') : slotName(state.slot), [none, ...parts.map((part) => tile({ id: part.id, name: nameOf(part), meta: query ? slotName(part.slot) : null, picked: look.wear[part.slot]?.part === part.id, art: partArt(part), onPick: () => wearPart(part) }))])
    : h('div', { class: 'empty' }, h('h3', { text: t('look.no_parts') }), h('p', { text: t('look.no_parts_body') }));

  return [
    heading('rail.wear', 'outfit'),
    slotButtons,
    searchBox(state.partQuery, 'look.search_parts', (value) => { state.partQuery = value; emit('panel'); }),
    h('div', { class: 'grid-scroll' }, grid),
    !query && wornPart ? colorEditor(state.slot, worn, wornPart) : null,
  ];
}

/* ---------- motion ---------- */

const GHOST = { skin: '', hair: null, expression: 'neutral', motion: '', wear: {} };
const MOTION_POSE = { breathe: 'idle', sway: 'hips', wave: 'wave', nod: 'bow', hop: 'cheer', walk: 'walk', turn: 'arms-out' };

export function motionTab(advanced) {
  if (!lookOf(state.asset)) return needsCharacter();
  const look = lookOf(state.asset);
  const catalog = wardrobe.catalog;
  const query = state.poseQuery.trim().toLowerCase();
  const hit = (entry) => !query || [entry.name.id, entry.name.en, entry.id].some((text) => text.toLowerCase().includes(query));
  const posing = state.motionTab === 'pose';
  const grid = posing
    ? tiles(t('motion.poses'), catalog.poses.filter(hit).map((pose) => tile({ id: pose.id, name: nameOf(pose), picked: look.pose === pose.id, art: thumbnail({ ...GHOST, pose: pose.id }, catalog, { frame: 'body', ghost: true }), onPick: () => { play('pick'); editLook((draft) => { draft.pose = pose.id; }); } })))
    : tiles(t('motion.motions'), [
      tile({ id: 'motion-none', name: t('motion.still'), picked: !look.motion, art: emptyArt(), onPick: () => { play('pick'); editLook((draft) => { draft.motion = ''; }); } }),
      ...catalog.motions.filter(hit).map((motion) => tile({ id: motion.id, name: nameOf(motion), picked: look.motion === motion.id, art: thumbnail({ ...GHOST, pose: MOTION_POSE[motion.id] || 'idle' }, catalog, { frame: 'body', ghost: true }), onPick: () => { play('pick'); state.motionPlaying = true; editLook((draft) => { draft.motion = motion.id; }); } })),
    ]);
  return [
    heading('rail.motion', 'pose'),
    segmented(t('motion.kind'), [{ value: 'pose', label: t('motion.poses') }, { value: 'motion', label: t('motion.motions') }], state.motionTab, (value) => { state.motionTab = value; play('tab'); emit('panel'); }),
    searchBox(state.poseQuery, posing ? 'motion.search_pose' : 'motion.search_motion', (value) => { state.poseQuery = value; emit('panel'); }),
    !posing && look.motion ? h('button', { class: 'btn btn-secondary btn-wide', type: 'button', 'aria-pressed': String(state.motionPlaying), onClick: () => run('motion.toggle') }, icon(state.motionPlaying ? 'pause' : 'play', 18), h('span', { text: t(state.motionPlaying ? 'motion.pause' : 'motion.play') })) : null,
    h('div', { class: 'grid-scroll' }, grid),
    advanced(),
  ];
}

/* ---------- face ---------- */

const BUILD_STEPS = [[-40, 'thin'], [-18, 'slim'], [0, 'average'], [22, 'stocky'], [44, 'heavy']];
const buildName = (build) => BUILD_STEPS.reduce((best, step) => (Math.abs(step[0] - build) < Math.abs(best[0] - build) ? step : best))[1];

export function faceTab() {
  if (!lookOf(state.asset)) return needsCharacter();
  const look = lookOf(state.asset);
  const catalog = wardrobe.catalog;
  const face = { eyes: '', nose: '', mouth: '', marks: [], ...look.face };
  const head = (extra) => ({ skin: look.skin, hair: look.hair, face, build: look.build, expression: 'neutral', pose: 'idle', motion: '', wear: {}, ...extra });
  const hairColor = look.hair?.colors?.[0] || catalog.hair_colors[0];
  const setFace = (change) => { play('pick'); editLook((draft) => { draft.face = { eyes: '', nose: '', mouth: '', marks: [], ...draft.face }; change(draft.face); }); };
  // One shape of the face: a row of heads that differ only in that shape.
  const shape = (key, entries) => [
    h('h3', { class: 'section-title', text: t(`face.${key}`) }),
    tiles(t(`face.${key}`), entries.map((entry) => tile({
      id: `${key}-${entry.id}`, name: nameOf(entry), picked: (face[key] || entries[0].id) === entry.id,
      art: thumbnail(head({ face: { ...face, [key]: entry.id } }), catalog, { frame: 'head' }),
      onPick: () => setFace((draft) => { draft[key] = entry.id; }),
    }))),
  ];
  const buildId = uid('build');
  const slider = h('input', { id: buildId, type: 'range', min: -50, max: 50, step: 1, value: look.build || 0, 'aria-describedby': `${buildId}-value`,
    onInput: () => { document.getElementById(`${buildId}-value`).textContent = t(`build.${buildName(Number(slider.value))}`); editLook((draft) => { draft.build = Number(slider.value); }, { coalesce: 'build' }); } });
  return [
    heading('rail.face', 'identity'),
    h('h3', { class: 'section-title', text: t('face.expression') }),
    tiles(t('face.expression'), catalog.expressions.map((expression) => tile({ id: expression.id, name: nameOf(expression), picked: look.expression === expression.id, art: thumbnail(head({ expression: expression.id }), catalog, { frame: 'head' }), onPick: () => { play('pick'); editLook((draft) => { draft.expression = expression.id; }); } }))),
    shape('eyes', catalog.eyes),
    shape('nose', catalog.noses),
    shape('mouth', catalog.mouths),
    h('h3', { class: 'section-title', text: t('face.marks') }),
    h('p', { class: 'hint', text: t('face.marks_hint') }),
    tiles(t('face.marks'), catalog.marks.map((mark) => tile({
      id: `mark-${mark.id}`, name: nameOf(mark), picked: face.marks.includes(mark.id),
      art: thumbnail(head({ face: { ...face, marks: [mark.id] } }), catalog, { frame: 'head' }),
      onPick: () => setFace((draft) => { draft.marks = draft.marks.includes(mark.id) ? draft.marks.filter((id) => id !== mark.id) : [...draft.marks, mark.id]; }),
    }))),
    h('h3', { class: 'section-title', text: t('face.hair') }),
    tiles(t('face.hair'), [
      tile({ id: 'hair-none', name: t('face.no_hair'), picked: !look.hair, art: emptyArt(), onPick: () => { play('pick'); editLook((draft) => { draft.hair = null; }); } }),
      ...catalog.hair.map((hair) => tile({ id: hair.id, name: nameOf(hair), picked: look.hair?.part === hair.id, art: thumbnail(head({ hair: { part: hair.id, colors: [hairColor] } }), catalog, { frame: 'hair' }), onPick: () => { play('pick'); editLook((draft) => { draft.hair = { part: hair.id, colors: draft.hair?.colors || [] }; }); } })),
    ]),
    look.hair ? [h('h3', { class: 'section-title', text: t('face.hair_color') }), swatches(t('face.hair_color'), catalog.hair_colors, hairColor, (value, dragging) => editLook((draft) => { draft.hair.colors = [value]; }, { coalesce: dragging ? 'hair.color' : null }))] : null,
    h('h3', { class: 'section-title', text: t('face.skin') }),
    swatches(t('face.skin'), catalog.skins, look.skin, (value, dragging) => editLook((draft) => { draft.skin = value; }, { coalesce: dragging ? 'skin' : null })),
    h('h3', { class: 'section-title', text: t('face.body') }),
    h('div', { class: 'field' },
      h('label', { for: buildId }, t('face.build'), ' · ', h('strong', { id: `${buildId}-value`, text: t(`build.${buildName(look.build || 0)}`) })),
      slider,
      segmented(t('face.build'), BUILD_STEPS.map(([value, key]) => ({ value, label: t(`build.${key}`) })), BUILD_STEPS.find(([, key]) => key === buildName(look.build || 0))[0], (value) => { play('pick'); editLook((draft) => { draft.build = value; }); })),
  ];
}

/* ---------- actions ---------- */

const list = (items) => new Intl.ListFormat(language(), { style: 'long', type: 'conjunction' }).format(items);

async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { return false; }
}

/** Finds the JSON object in a model's answer, with or without a code fence or chatter around it. */
function readRecipe(text) {
  const from = text.indexOf('{');
  const to = text.lastIndexOf('}');
  if (from < 0 || to <= from) return null;
  try {
    const recipe = JSON.parse(text.slice(from, to + 1));
    return recipe && typeof recipe === 'object' && !Array.isArray(recipe) ? recipe : null;
  } catch { return null; }
}

/** Makes sure a character is open, creating a fresh one when needed. */
async function ensureCharacter() {
  if (state.asset?.type === 'character') return true;
  await run('character.new');
  return state.asset?.type === 'character';
}

export function wardrobeActions({ guarded }) {
  return {
    'look.compose': (text) => guarded(async () => {
      if (!text.trim()) { state.compose.result = t('compose.empty'); emit('panel'); return; }
      // Ask first, create second: words nobody knows must not leave an empty character behind.
      const composed = await api.post('/wardrobe/compose', { text, base: lookOf(state.asset) || defaultLook() });
      state.compose.missed = !composed.matched.length;
      if (!composed.matched.length && state.llm.status?.ready && state.llm.status.auto && state.llm.status.model) {
        // Nobody knows these words: the connected model is asked to write the recipe.
        await run('llm.create', { brief: text, type: 'character' });
        state.compose.result = state.llm.note;
        state.compose.missed = !state.llm.done;
      } else if (!composed.matched.length) {
        state.compose.result = t('compose.no_match');
        play('error');
      } else if (!(await ensureCharacter())) {
        return;
      } else {
        const words = list(composed.matched.map((id) => nameOf(wardrobe.catalog.words.find((word) => word.id === id))));
        const parts = composed.applied.map((entry) => nameOf(partOf(entry.part)));
        state.compose.result = parts.length ? t('compose.applied', { words, parts: list(parts) }) : t('compose.adjusted', { words });
        editLook((look) => { Object.assign(look, composed.look); });
        play('roll');
      }
      emit('panel');
    }),
    'look.random': () => guarded(async () => {
      if (!(await ensureCharacter())) return;
      const locked = state.asset.locks.filter((key) => ['identity', 'outfit', 'pose'].includes(key));
      const rolled = await api.post('/wardrobe/random', { base: lookOf(state.asset), locked });
      editLook((look) => { Object.assign(look, rolled.look); });
      play('roll');
    }),
    'motion.toggle': () => { state.motionPlaying = !state.motionPlaying; emit('panel'); emit('view'); },
    // The connected model: settings (never the key itself), its model list, and writing an asset.
    'llm.load': async () => { try { state.llm.status = await api.get('/llm'); } catch { state.llm.status = null; } },
    'llm.models': async () => {
      const llm = state.llm;
      llm.modelsState = 'loading';
      try {
        llm.models = (await api.get('/llm/models')).models;
        llm.modelsState = 'ready';
      } catch (error) {
        llm.modelsState = 'error';
        llm.modelsError = error.message;
      }
      emit('panel');
    },
    'llm.set': (change) => guarded(async () => {
      state.llm.status = await api.put('/llm', change);
      if ('base_url' in change || 'api_key' in change) { state.llm.modelsState = 'idle'; state.llm.models = []; toast(t('llm.saved'), 'success'); }
      emit('panel');
    }),
    'llm.create': async ({ brief, type }) => {
      const llm = state.llm;
      if (llm.busy) return;
      if (!llm.status?.model) { llm.note = t('llm.choose_model'); state.folds.add('recipe.title'); emit('panel'); return; }
      Object.assign(llm, { busy: true, done: false, note: t('llm.asking', { model: llm.status.model }) });
      state.recipe.issues = [];
      state.compose.result = llm.note;
      emit('panel');
      try {
        const written = await api.post('/llm/recipes', { brief, type });
        llm.note = t(written.attempts > 1 ? 'llm.done_corrected' : 'llm.done', { model: written.model, name: written.asset.name, attempts: written.attempts });
        llm.done = true;
        llm.busy = false;
        await run('asset.adopt', written);
      } catch (error) {
        play('error');
        if (error.code === 'validation_failed') {
          state.recipe.issues = error.issues;
          llm.note = t('llm.gave_up', { model: llm.status.model });
        } else {
          // The service's own words: usually "this model is unavailable, pick another".
          llm.note = t('llm.failed', { model: llm.status.model, reason: error.message });
        }
        state.folds.add('recipe.title');
      }
      llm.busy = false;
      emit('panel');
    },
    // The recipe door: hand a language model the catalogue, take a recipe back.
    'recipe.open': (brief) => { if (brief) state.recipe.brief = brief; state.folds.add('recipe.title'); state.rail = 'library'; emit('rail'); document.getElementById('recipe-brief')?.scrollIntoView({ block: 'center' }); },
    'recipe.prompt': () => guarded(async () => {
      const { prompt } = await api.get('/recipes/prompt', { brief: state.recipe.brief, type: state.recipe.type });
      state.recipe.prompt = prompt;
      const copied = await copyText(prompt);
      toast(t(copied ? 'recipe.prompt_copied' : 'recipe.copy_by_hand'), copied ? 'success' : 'info');
      emit('panel');
    }),
    'recipe.create': () => guarded(async () => {
      const recipe = readRecipe(state.recipe.answer);
      state.recipe.issues = [];
      state.recipe.error = recipe ? '' : t('recipe.not_json');
      if (!recipe) { play('error'); emit('panel'); return; }
      if (!recipe.brief && state.recipe.brief) recipe.brief = state.recipe.brief;
      try {
        const saved = await api.post('/recipes', recipe);
        state.recipe.answer = '';
        await run('asset.adopt', saved);
      } catch (error) {
        if (error.code !== 'validation_failed') throw error;
        // What is wrong goes back to the writer, field by field.
        state.recipe.issues = error.issues;
        play('error');
        emit('panel');
      }
    }),
    'recipe.copy_issues': async () => {
      const lines = state.recipe.issues.map((issue) => `${issue.field}: ${issue.code}${issue.detail ? ` (${issue.detail})` : ''}`);
      toast(t((await copyText(`${t('recipe.fix_request')}\n${lines.join('\n')}`)) ? 'recipe.issues_copied' : 'recipe.copy_by_hand'), 'success');
    },
    'recipe.copy_asset': () => guarded(async () => {
      const recipe = await api.get(`/assets/${state.asset.id}/recipe`);
      toast(t((await copyText(JSON.stringify(recipe, null, 2))) ? 'recipe.asset_copied' : 'recipe.copy_by_hand'), 'success');
    }),
  };
}
