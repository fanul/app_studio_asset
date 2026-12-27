// The panel beside the rail. The four figure tabs live in wardrobe.js; this file holds
// the form-driven parts (files, metadata, relations, generator, quality gate) and the
// router. One shared editor for every asset type: which sections appear depends on the
// capabilities the server reports for the type.

import { h, clear, uid, hasFocusWithin, add } from './dom.js';
import { icon } from './icons.js';
import { t, tOr, language } from './i18n.js';
import { api, mediaUrl } from './api.js';
import { state, on, emit, run, edit } from './store.js';
import { toastError } from './dialogs.js';
import { libraryTab, wearTab, motionTab, faceTab } from './wardrobe.js';
import { candidateTray } from './canvas.js';
import { lastRequest } from './api.js';

const getPath = (object, path) => path.split('.').reduce((value, key) => (value === null || value === undefined ? undefined : value[key]), object);

function setPath(object, path, value) {
  const keys = path.split('.');
  let target = object;
  for (const key of keys.slice(0, -1)) {
    if (target[key] === null || target[key] === undefined) target[key] = {};
    target = target[key];
  }
  target[keys.at(-1)] = value;
}

const typeMeta = () => state.meta.asset_types.find((entry) => entry.type === state.asset?.type) || { capabilities: [], components: [] };
const can = (capability) => typeMeta().capabilities.includes(capability);
const isLocked = (key) => !!state.asset?.locks.includes(key);
const issuesFor = (field) => state.issues.filter((issue) => issue.field === field || issue.field.startsWith(`${field}.`));

/* ---------- form building blocks ---------- */

function wrap(labelText, control, { hint, issues = [] } = {}) {
  const id = control.id || (control.id = uid('f'));
  const describedBy = [];
  const extras = [];
  if (hint) { const hintId = `${id}-hint`; describedBy.push(hintId); extras.push(h('p', { class: 'hint', id: hintId, text: hint })); }
  for (const [index, issue] of issues.entries()) {
    const issueId = `${id}-issue-${index}`;
    describedBy.push(issueId);
    extras.push(h('p', { class: `field-issue is-${issue.severity}`, id: issueId }, icon(issue.severity === 'error' ? 'error' : 'warn', 16), h('span', { text: t(`issue.${issue.code}`, { detail: issue.detail }) })));
  }
  if (describedBy.length) control.setAttribute('aria-describedby', describedBy.join(' '));
  if (issues.some((issue) => issue.severity === 'error')) control.setAttribute('aria-invalid', 'true');
  return h('div', { class: 'field' }, h('label', { for: id, text: labelText }), control, extras);
}

function textField(path, labelKey, { multiline = false, readOnly = false, hint, field } = {}) {
  const value = getPath(state.asset, path) ?? '';
  const control = multiline ? h('textarea', { rows: 3, value, readonly: readOnly }) : h('input', { type: 'text', value, readonly: readOnly, autocomplete: 'off' });
  control.addEventListener('input', () => edit((asset) => setPath(asset, path, control.value), { coalesce: path }));
  return wrap(t(labelKey), control, { hint, issues: issuesFor(field || path) });
}

function numberField(path, labelKey, { step = 0.01, min, max, nullable = false, hint } = {}) {
  const value = getPath(state.asset, path);
  const control = h('input', { type: 'number', step, min, max, value: value ?? '', inputmode: 'decimal' });
  control.addEventListener('input', () => {
    const parsed = control.value === '' ? (nullable ? null : 0) : Number(control.value);
    if (Number.isFinite(parsed) || parsed === null) edit((asset) => setPath(asset, path, parsed), { coalesce: path });
  });
  return wrap(t(labelKey), control, { hint });
}

/** A string array edited as comma-separated text. */
function listField(path, labelKey, { hint } = {}) {
  const control = h('input', { type: 'text', value: (getPath(state.asset, path) || []).join(', '), autocomplete: 'off' });
  control.addEventListener('input', () => {
    const values = control.value.split(',').map((part) => part.trim()).filter(Boolean);
    edit((asset) => setPath(asset, path, values), { coalesce: path });
  });
  return wrap(t(labelKey), control, { hint: hint || t('hint.comma_separated') });
}

function selectControl(options, value, onChange, { placeholder } = {}) {
  const control = h('select', { onChange: () => onChange(control.value) },
    placeholder !== undefined ? h('option', { value: '', text: placeholder }) : null,
    options.map((option) => h('option', { value: option.value, text: option.label, selected: option.value === value })));
  control.value = value ?? '';
  return control;
}

function selectField(path, labelKey, options, { placeholder, nullable = false } = {}) {
  const control = selectControl(options, getPath(state.asset, path) ?? '', (value) => {
    edit((asset) => setPath(asset, path, value === '' && nullable ? null : value), { source: 'structure' });
  }, { placeholder });
  return wrap(t(labelKey), control, { issues: issuesFor(path) });
}

function lockToggle(key) {
  const locked = isLocked(key);
  const label = t(locked ? 'lock.locked' : 'lock.unlocked', { name: t(`component.${key}`) });
  return h('button', {
    class: `btn btn-icon ${locked ? 'is-on' : 'btn-ghost'}`, type: 'button', 'aria-pressed': String(locked), 'aria-label': label, title: label,
    onClick: () => run('asset.toggleLock', key),
  }, icon(locked ? 'lock' : 'unlock', 18));
}

function group(titleKey, children, { lock, action } = {}) {
  const locked = lock && isLocked(lock);
  return h('section', { class: `group${locked ? ' is-locked' : ''}` },
    h('div', { class: 'group-head' },
      h('h3', { text: t(titleKey) }),
      locked ? h('span', { class: 'badge badge-lock' }, icon('lock', 14), t('lock.badge')) : null,
      action || null,
      lock && typeMeta().components.includes(lock) ? lockToggle(lock) : null),
    children);
}

function iconButton(name, labelKey, onClick, { kind = 'ghost', params } = {}) {
  const label = t(labelKey, params);
  return h('button', { class: `btn btn-icon btn-${kind}`, type: 'button', 'aria-label': label, title: label, onClick }, icon(name, 18));
}

function button(labelKey, onClick, { kind = 'secondary', iconName, disabled = false, params } = {}) {
  return h('button', { class: `btn btn-${kind}`, type: 'button', disabled, onClick }, iconName ? icon(iconName, 18) : null, h('span', { text: t(labelKey, params) }));
}

function empty(titleKey, bodyKey, action) {
  return h('div', { class: 'empty' }, h('span', { class: 'empty-icon' }, icon('info', 22)), h('h3', { text: t(titleKey) }), h('p', { text: t(bodyKey) }), action || null);
}

const assetOptions = (filter) => state.catalog.filter((view) => view.asset.id !== state.asset?.id).filter(filter).map((view) => ({ value: view.asset.id, label: view.asset.name }));

async function pickFile(accept = 'image/png,image/jpeg,image/webp,image/gif,image/svg+xml') {
  return new Promise((resolve) => {
    const input = h('input', { type: 'file', accept });
    input.addEventListener('change', async () => {
      const file = input.files[0];
      if (!file) return resolve(null);
      try { resolve(await api.upload(file)); } catch (error) { toastError(error); resolve(null); }
    });
    input.click();
  });
}

/* ---------- panels ---------- */

const drafts = { type: 'character', name: '', template: '', packageName: '', stageName: '' };

/** A collapsible section for the less common controls; it remembers whether it was open. */
function fold(titleKey, children, { id = titleKey, params } = {}) {
  const details = h('details', { class: 'fold', open: state.folds.has(id) },
    h('summary', { class: 'fold-head' }, h('span', { text: t(titleKey, params) }), icon('chevron', 18)),
    h('div', { class: 'fold-body' }, children));
  details.addEventListener('toggle', () => { if (details.open) state.folds.add(id); else state.folds.delete(id); });
  return details;
}

/**
 * A dropdown you can type in. `options` are `{ value, hint }`; typing filters them by
 * every word typed, arrow keys move, Enter picks, Escape puts the old value back.
 */
function combobox({ id, label, options, value, placeholder, emptyText, onPick }) {
  const listId = uid('combo');
  let current = value || '';
  let shown = [];
  let active = -1;
  const input = h('input', { id, type: 'text', role: 'combobox', class: 'combo-input', value: current, placeholder, autocomplete: 'off', spellcheck: 'false', 'aria-expanded': 'false', 'aria-controls': listId, 'aria-autocomplete': 'list' });
  const list = h('ul', { class: 'combo-list', id: listId, role: 'listbox', 'aria-label': label, hidden: true });
  const close = () => { list.hidden = true; input.setAttribute('aria-expanded', 'false'); input.removeAttribute('aria-activedescendant'); };
  const mark = () => {
    [...list.children].forEach((item, index) => item.setAttribute('aria-selected', String(index === active)));
    const item = shown.length ? list.children[active] : null;
    if (item) { input.setAttribute('aria-activedescendant', item.id); item.scrollIntoView({ block: 'nearest' }); }
  };
  const pick = (option) => { current = option.value; input.value = current; close(); onPick(current); };
  const open = (filtering) => {
    const terms = filtering ? input.value.toLowerCase().split(/\s+/).filter(Boolean) : [];
    shown = options.filter((option) => terms.every((term) => `${option.value} ${option.hint || ''}`.toLowerCase().includes(term)));
    active = filtering ? 0 : Math.max(0, shown.findIndex((option) => option.value === current));
    list.replaceChildren(...(shown.length
      ? shown.map((option, index) => h('li', { class: 'combo-option', role: 'option', id: `${listId}-${index}`, 'aria-selected': 'false', onPointerdown: (event) => { event.preventDefault(); pick(option); } },
        h('span', { class: 'combo-value', text: option.value }), option.hint ? h('span', { class: 'combo-hint', text: option.hint }) : null))
      : [h('li', { class: 'combo-empty', text: emptyText })]));
    list.hidden = false;
    input.setAttribute('aria-expanded', 'true');
    mark();
  };
  input.addEventListener('focus', () => { input.select(); open(false); });
  input.addEventListener('input', () => open(true));
  input.addEventListener('blur', () => { close(); input.value = current; });
  input.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (list.hidden) { open(false); return; }
      if (shown.length) { active = (active + (event.key === 'ArrowDown' ? 1 : -1) + shown.length) % shown.length; mark(); }
    } else if (event.key === 'Enter' && !list.hidden && shown[active]) {
      event.preventDefault();
      pick(shown[active]);
    } else if (event.key === 'Escape' && !list.hidden) {
      event.stopPropagation();
      close();
      input.value = current;
    }
  });
  const toggle = h('button', { class: 'btn btn-icon btn-ghost combo-toggle', type: 'button', tabindex: '-1', 'aria-label': label, title: label, onPointerdown: (event) => { event.preventDefault(); if (list.hidden) input.focus(); else input.blur(); } }, icon('chevron', 18));
  return h('div', { class: 'combo' }, input, toggle, list);
}

const hostOf = (url) => { try { return new URL(url).host; } catch { return url; } };
const tokens = (count) => (count >= 1e6 ? `${Math.round(count / 1e5) / 10}M` : `${Math.round(count / 1000)}K`);

/** Where the language model lives: base URL, key and model. The key is write-only. */
function connectionFields(status) {
  const base = h('input', { type: 'url', value: status?.base_url || '', placeholder: 'https://api.example.com/v1', autocomplete: 'off', spellcheck: 'false' });
  const key = h('input', { type: 'password', value: '', placeholder: t(status?.key_set ? 'llm.key_saved' : 'llm.key_placeholder'), autocomplete: 'off', spellcheck: 'false' });
  return [
    wrap(t('llm.base_url'), base, { hint: t('llm.base_url_hint') }),
    wrap(t('llm.api_key'), key, { hint: t('llm.key_hint') }),
    // An empty key field means "keep the stored key": only a typed key is sent.
    button('llm.save', () => run('llm.set', { base_url: base.value, ...(key.value ? { api_key: key.value } : {}) }), { iconName: 'check' }),
  ];
}

function connection() {
  const llm = state.llm;
  const status = llm.status;
  if (!status?.ready) return group('llm.title', [h('p', { class: 'hint', text: t('llm.not_ready') }), connectionFields(status)]);
  if (llm.modelsState === 'idle') run('llm.models');
  const options = llm.models.map((model) => ({ value: model.id, hint: [model.owner, model.context ? t('llm.context', { size: tokens(model.context) }) : ''].filter(Boolean).join(' · ') }));
  const autoId = uid('auto');
  const modelId = uid('model');
  return group('llm.title', [
    h('p', { class: 'hint', text: t('llm.connected', { host: hostOf(status.base_url), count: llm.models.length }) }),
    h('div', { class: 'field' },
      h('label', { for: modelId, text: t('llm.model') }),
      combobox({ id: modelId, label: t('llm.model'), options, value: status.model, placeholder: t('llm.model_placeholder'), emptyText: t(llm.modelsState === 'loading' ? 'llm.models_loading' : 'llm.no_models'), onPick: (model) => run('llm.set', { model }) }),
      h('p', { class: 'hint', text: t('llm.model_hint') })),
    llm.modelsState === 'error' ? h('p', { class: 'field-issue is-error' }, icon('error', 16), h('span', { text: llm.modelsError }), button('common.retry', () => run('llm.models'), { kind: 'ghost' })) : null,
    h('div', { class: 'choice' }, h('input', { type: 'checkbox', id: autoId, checked: status.auto, onChange: (event) => run('llm.set', { auto: event.target.checked }) }), h('label', { for: autoId, text: t('llm.auto') })),
    fold('llm.change', connectionFields(status)),
  ]);
}

/** The recipe door: a connected model writes the recipe, or any model does by copy and paste. */
function recipeFold() {
  const draft = state.recipe;
  const llm = state.llm;
  const ready = !!llm.status?.ready;
  const types = state.meta.asset_types.map((entry) => ({ value: entry.type, label: t(`type.${entry.type}`) }));
  const brief = h('textarea', { id: 'recipe-brief', rows: 2, maxlength: 600, value: draft.brief, placeholder: t('recipe.brief_placeholder'), onInput: () => { draft.brief = brief.value; } });
  const answer = h('textarea', { rows: 5, class: 'mono', spellcheck: 'false', value: draft.answer, placeholder: t('recipe.answer_placeholder'), onInput: () => { draft.answer = answer.value; } });
  if (draft.error) answer.setAttribute('aria-invalid', 'true');
  const needBrief = () => { if (draft.brief.trim()) return false; brief.setAttribute('aria-invalid', 'true'); brief.focus(); return true; };
  const manual = [
    h('ol', { class: 'steps' },
      h('li', {},
        button('recipe.copy_prompt', () => { if (!needBrief()) run('recipe.prompt'); }, { iconName: 'copy' }),
        draft.prompt ? h('details', {}, h('summary', { class: 'hint', text: t('recipe.show_prompt') }), h('textarea', { rows: 6, class: 'mono', readonly: true, value: draft.prompt, 'aria-label': t('recipe.show_prompt') })) : null),
      h('li', {}, h('p', { text: t('recipe.step_model') })),
      h('li', {},
        wrap(t('recipe.answer'), answer),
        draft.error ? h('p', { class: 'field-issue is-error' }, icon('error', 16), h('span', { text: draft.error })) : null,
        button('recipe.create', () => run('recipe.create'), { kind: ready ? 'secondary' : 'primary', iconName: 'plus' }))),
  ];
  return fold('recipe.title', [
    h('p', { class: 'hint', text: t(ready ? 'llm.hint' : 'recipe.hint') }),
    connection(),
    group('recipe.request', [
      wrap(t('recipe.brief'), brief),
      wrap(t('field.type'), selectControl(types, draft.type, (value) => { draft.type = value; })),
      ready ? button(llm.busy ? 'llm.asking_short' : 'llm.create', () => { if (!needBrief()) run('llm.create', { brief: draft.brief, type: draft.type }); }, { kind: 'primary', iconName: 'generate', disabled: llm.busy, params: { model: llm.status.model || t('llm.no_model') } }) : null,
      h('p', { class: 'llm-note', role: 'status', 'aria-busy': String(llm.busy) }, llm.note ? h('span', { text: llm.note }) : null),
      draft.issues.length ? [
        h('ul', { class: 'issues' }, draft.issues.map((issue) => h('li', { class: 'issue is-error' }, icon('error', 18), h('span', { class: 'row-main' }, h('strong', { text: t(`issue.${issue.code}`, { detail: issue.detail }) }), h('span', { class: 'muted', text: issue.field }))))),
        button('recipe.copy_issues', () => run('recipe.copy_issues'), { kind: 'ghost', iconName: 'copy' }),
      ] : null,
    ]),
    ready ? fold('recipe.manual', manual) : group('recipe.manual', manual),
    state.asset ? button('recipe.copy_asset', () => run('recipe.copy_asset'), { kind: 'ghost', iconName: 'copy', params: { name: state.asset.name } }) : null,
  ]);
}

const SHAPES = ['ball', 'box', 'cylinder', 'cone', 'capsule', 'torus'];

/** "Shape": the 3D form of an asset that is not a character, piece by piece. */
function shapePanel() {
  const model = state.asset.model;
  const title = h('h2', { class: 'panel-title', id: 'panel-title', text: t('rail.shape') });
  if (!model) {
    return [title, empty('shape.none', 'shape.none_body', h('div', { class: 'btn-row' },
      button('shape.start', () => edit((asset) => { asset.model = { palette: ['#3F7FB5', '#FAFAF7'], pieces: [{ shape: 'box', size: [0.6, 0.6, 0.6], at: [0, 0.3, 0], turn: [0, 0, 0], color: 0, round: 0.05 }] }; }, { source: 'structure' }), { kind: 'primary', iconName: 'plus' }),
      button('recipe.ask', () => { state.recipe.type = state.asset.type; run('recipe.open', state.asset.name); }, { iconName: 'generate' })))];
  }
  const triple = (path, labelKey, step, min) => h('div', { class: 'field' }, h('span', { class: 'label', text: t(labelKey) }),
    h('div', { class: 'field-row' }, ['x', 'y', 'z'].map((axis, index) => numberField(`${path}.${index}`, `field.${axis}`, { step, min }))));
  const json = h('textarea', { rows: 8, class: 'mono', spellcheck: 'false', value: JSON.stringify(model, null, 1) });
  json.addEventListener('change', () => {
    try {
      const parsed = JSON.parse(json.value);
      if (!Array.isArray(parsed?.palette) || !Array.isArray(parsed?.pieces)) throw new Error('not a model');
      json.removeAttribute('aria-invalid');
      edit((asset) => { asset.model = parsed; }, { source: 'structure' });
    } catch { json.setAttribute('aria-invalid', 'true'); }
  });
  return [
    title,
    group('shape.palette', [
      h('p', { class: 'hint', text: t('shape.palette_hint') }),
      h('ul', { class: 'swatches' }, model.palette.map((color, index) => {
        const valid = /^#[0-9a-fA-F]{6}$/.test(color);
        const picker = h('input', { type: 'color', value: valid ? color : '#888888', 'aria-label': t('appearance.color_n', { n: index + 1 }), onInput: () => edit((asset) => { asset.model.palette[index] = picker.value.toUpperCase(); }, { coalesce: `model.palette.${index}` }) });
        const used = model.pieces.some((piece) => piece.color === index);
        return h('li', {}, picker, h('code', { text: `${index + 1} · ${color}` }),
          used ? null : iconButton('trash', 'common.remove_named', () => edit((asset) => { asset.model.palette.splice(index, 1); for (const piece of asset.model.pieces) if (piece.color > index) piece.color -= 1; }, { source: 'structure' }), { params: { name: color } }));
      })),
      model.palette.length < 8 ? button('appearance.add_color', () => edit((asset) => asset.model.palette.push('#9AA3AD'), { source: 'structure' }), { iconName: 'plus' }) : null,
    ], { lock: 'item_geometry' }),
    group('shape.pieces', [
      h('p', { class: 'hint', text: t('shape.pieces_hint') }),
      model.pieces.map((piece, index) => {
        const path = `model.pieces.${index}`;
        return fold('shape.piece_n', [
          wrap(t('shape.kind'), selectControl(SHAPES.map((shape) => ({ value: shape, label: t(`shape.kind_${shape}`) })), piece.shape, (value) => edit((asset) => { asset.model.pieces[index].shape = value; }, { source: 'structure' }))),
          triple(`${path}.size`, 'shape.size', 0.05, 0.01),
          triple(`${path}.at`, 'shape.at', 0.05),
          triple(`${path}.turn`, 'shape.turn', 5),
          piece.shape === 'box' ? numberField(`${path}.round`, 'shape.round', { step: 0.01, min: 0 }) : null,
          wrap(t('shape.color'), selectControl(model.palette.map((color, at) => ({ value: String(at), label: `${at + 1} · ${color}` })), String(piece.color), (value) => edit((asset) => { asset.model.pieces[index].color = Number(value); }, { source: 'structure' }))),
          h('div', { class: 'btn-row' },
            button('shape.duplicate', () => edit((asset) => { const copy = structuredClone(asset.model.pieces[index]); copy.at[0] += 0.2; asset.model.pieces.splice(index + 1, 0, copy); }, { source: 'structure' }), { iconName: 'copy' }),
            button('common.remove', () => edit((asset) => asset.model.pieces.splice(index, 1), { source: 'structure' }), { kind: 'ghost', iconName: 'trash' })),
        ], { id: `piece-${index}`, params: { n: index + 1, kind: t(`shape.kind_${piece.shape}`) } });
      }),
      model.pieces.length < 64 ? button('shape.add', () => edit((asset) => asset.model.pieces.push({ shape: 'ball', size: [0.3, 0.3, 0.3], at: [0, 0.6, 0], turn: [0, 0, 0], color: 0, round: 0 }), { source: 'structure' }), { iconName: 'plus' }) : null,
    ], { lock: 'item_geometry' }),
    fold('shape.json', [wrap(t('shape.json_label'), json, { hint: t('shape.json_hint') }), button('recipe.ask', () => { state.recipe.type = state.asset.type; run('recipe.open', state.asset.name); }, { iconName: 'generate' })]),
  ];
}

function libraryExtras() {
  const nameInput = h('input', { type: 'text', value: drafts.name, autocomplete: 'off', maxlength: 120, onInput: () => { drafts.name = nameInput.value; } });
  const types = state.meta.asset_types.map((entry) => ({ value: entry.type, label: t(`type.${entry.type}`) }));
  const templates = state.catalog.filter((view) => view.asset.template && view.asset.type === drafts.type).map((view) => ({ value: view.asset.id, label: view.asset.name }));
  const create = async () => {
    if (!drafts.name.trim()) { nameInput.setAttribute('aria-invalid', 'true'); nameInput.focus(); return; }
    await run('asset.create', { type: drafts.type, name: drafts.name, template_id: drafts.template || null });
    drafts.name = '';
  };
  const stageInput = h('input', { type: 'text', value: drafts.stageName, autocomplete: 'off', maxlength: 80, onInput: () => { drafts.stageName = stageInput.value; } });

  return fold('library.more', [
    group('library.new', [
      wrap(t('field.type'), selectControl(types, drafts.type, (value) => { drafts.type = value; drafts.template = ''; renderPanel(); })),
      wrap(t('field.name'), nameInput),
      wrap(t('library.template'), selectControl(templates, drafts.template, (value) => { drafts.template = value; }, { placeholder: t('library.blank') })),
      button('library.create', create, { kind: 'primary', iconName: 'plus' }),
    ]),
    group('library.stages', [
      state.stages.length
        ? h('ul', { class: 'rows' }, state.stages.map((stage) => h('li', { class: 'row' },
          h('span', { class: 'row-main' }, h('strong', { text: stage.name }), h('span', { class: 'muted', text: t('stage.summary', { actors: stage.actors.length, version: stage.version }) })),
          button('common.open', () => run('stage.open', stage.id), { kind: 'secondary' }))))
        : h('p', { class: 'muted', text: t('library.no_stages') }),
      wrap(t('stage.name'), stageInput),
      button('library.new_stage', async () => {
        if (!drafts.stageName.trim()) { stageInput.setAttribute('aria-invalid', 'true'); stageInput.focus(); return; }
        await run('stage.create', drafts.stageName);
        drafts.stageName = '';
      }, { iconName: 'stage' }),
    ]),
    group('library.import', [
      h('p', { class: 'hint', text: t('library.import_hint') }),
      state.packages.length
        ? [wrap(t('library.package'), selectControl(state.packages.map((pkg) => ({ value: pkg.name, label: pkg.name })), drafts.packageName, (value) => { drafts.packageName = value; }, { placeholder: t('library.choose_package') })),
          button('library.import_action', () => drafts.packageName && run('asset.import', drafts.packageName), { iconName: 'import' })]
        : h('p', { class: 'muted', text: t('library.no_packages') }),
    ]),
    state.deleted.length ? group('library.deleted', [
      h('ul', { class: 'rows' }, state.deleted.map((view) => h('li', { class: 'row' },
        h('span', { class: 'row-main' }, h('strong', { text: view.asset.name }), h('span', { class: 'muted', text: t(`type.${view.asset.type}`) })),
        button('common.restore', () => run('asset.restore', view.asset.id))))),
    ]) : null,
  ]);
}

const generator = { target: 'active', type: 'character', prompt: '', negative: '', styleGuide: '', references: [], seed: 1, variants: 3, locks: [], scope: 'entire', component: '', pose: '', view: '' };

function generatePanel() {
  const asset = state.asset;
  if (!asset) generator.target = 'new';
  const forActive = generator.target === 'active' && asset;
  const type = forActive ? asset.type : generator.type;
  const components = state.meta.asset_types.find((entry) => entry.type === type)?.components || [];
  const lockable = ['identity', 'silhouette', 'palette', 'outfit', 'pose', 'item_geometry', 'anchors'].filter((key) => components.includes(key));
  const bind = (control, key, parse = (value) => value) => { control.addEventListener('input', () => { generator[key] = parse(control.value); }); return control; };
  const scopeName = uid('scope');
  const targetName = uid('target');

  const submit = async () => {
    await run('generate.run', {
      asset_id: forActive ? asset.id : null,
      type,
      prompt: generator.prompt,
      negative_prompt: generator.negative,
      style_guide_id: generator.styleGuide || null,
      reference_images: generator.references,
      seed: generator.seed,
      variants: generator.variants,
      locks: generator.locks.filter((key) => lockable.includes(key)),
      scope: generator.scope,
      component: generator.scope === 'component' ? (generator.component || state.component || components[0]) : null,
      pose_state: generator.pose,
      view: generator.view || null,
    });
  };

  const radio = (name, value, current, labelText, onChange) => {
    const id = uid('r');
    return h('div', { class: 'choice' }, h('input', { type: 'radio', id, name, value, checked: current === value, onChange }), h('label', { for: id, text: labelText }));
  };

  return [
    h('p', { class: 'hint', text: t('generate.provider', { model: state.meta.provider.model }) }),
    group('generate.target', [
      h('fieldset', { class: 'choices' }, h('legend', { class: 'sr-only', text: t('generate.target') }),
        asset ? radio(targetName, 'active', generator.target, t('generate.target_active', { name: asset.name }), () => { generator.target = 'active'; renderPanel(); }) : null,
        radio(targetName, 'new', generator.target, t('generate.target_new'), () => { generator.target = 'new'; renderPanel(); })),
      forActive ? null : wrap(t('field.type'), selectControl(state.meta.asset_types.map((entry) => ({ value: entry.type, label: t(`type.${entry.type}`) })), generator.type, (value) => { generator.type = value; renderPanel(); })),
    ]),
    group('generate.request', [
      wrap(t('generate.prompt'), bind(h('textarea', { rows: 3, value: generator.prompt, maxlength: 2000 }), 'prompt')),
      wrap(t('generate.negative'), bind(h('input', { type: 'text', value: generator.negative }), 'negative')),
      wrap(t('generate.pose'), bind(h('input', { type: 'text', value: generator.pose }), 'pose')),
      wrap(t('generate.view'), selectControl(state.meta.views.map((view) => ({ value: view, label: t(`view.${view}`) })), generator.view, (value) => { generator.view = value; }, { placeholder: t('generate.any_view') })),
      wrap(t('generate.style_guide'), selectControl(assetOptions(() => true), generator.styleGuide, (value) => { generator.styleGuide = value; }, { placeholder: t('common.none') })),
      h('div', { class: 'field' },
        h('span', { class: 'label', text: t('generate.references') }),
        generator.references.length ? h('ul', { class: 'thumbs' }, generator.references.map((file, index) => h('li', {},
          h('img', { src: mediaUrl(file), alt: file.name, width: 56, height: 56 }),
          iconButton('x', 'common.remove_named', () => { generator.references.splice(index, 1); renderPanel(); }, { params: { name: file.name } })))) : null,
        button('generate.add_reference', async () => { const file = await pickFile(); if (file) { generator.references.push(file); renderPanel(); } }, { iconName: 'image' })),
      h('div', { class: 'field-row' },
        wrap(t('generate.seed'), bind(h('input', { type: 'number', min: 0, max: 4294967295, step: 1, value: generator.seed }), 'seed', (value) => Math.max(0, Math.trunc(Number(value) || 0)))),
        wrap(t('generate.variants'), bind(h('input', { type: 'number', min: 1, max: 4, step: 1, value: generator.variants }), 'variants', (value) => Math.min(4, Math.max(1, Math.trunc(Number(value) || 1))))),
        iconButton('dice', 'generate.random_seed', () => { generator.seed = Math.floor(Math.random() * 1e9); renderPanel(); })),
    ]),
    group('generate.locks', [
      h('p', { class: 'hint', text: t('generate.locks_hint') }),
      h('fieldset', { class: 'choices' }, h('legend', { class: 'sr-only', text: t('generate.locks') }),
        lockable.map((key) => {
          const id = uid('lock');
          const permanent = forActive && asset.locks.includes(key);
          return h('div', { class: 'choice' },
            h('input', { type: 'checkbox', id, checked: permanent || generator.locks.includes(key), disabled: permanent, onChange: (event) => { generator.locks = event.target.checked ? [...generator.locks, key] : generator.locks.filter((lock) => lock !== key); } }),
            h('label', { for: id }, t(`component.${key}`), permanent ? h('span', { class: 'muted', text: ` ${t('generate.locked_on_asset')}` }) : null));
        })),
    ]),
    group('generate.scope', [
      h('fieldset', { class: 'choices' }, h('legend', { class: 'sr-only', text: t('generate.scope') }),
        ['entire', 'component', 'unlocked'].map((scope) => radio(scopeName, scope, generator.scope, t(`scope.${scope}`), () => { generator.scope = scope; renderPanel(); }))),
      generator.scope === 'component' ? wrap(t('scope.which'), selectControl(components.map((key) => ({ value: key, label: t(`component.${key}`) })), generator.component || state.component || components[0], (value) => { generator.component = value; })) : null,
    ]),
    button('generate.run', submit, { kind: 'primary', iconName: 'generate' }),
    candidateTray(),
  ];
}

function pointRow(basePath, item, index, { rotation = false, equip = null, kind } = {}) {
  const path = `${basePath}.${index}`;
  const idInput = h('input', { type: 'text', value: item.id, 'aria-label': t('field.id'), autocomplete: 'off', onInput: () => edit((asset) => setPath(asset, `${path}.id`, idInput.value), { coalesce: `${path}.id` }) });
  const coordinate = (axis) => {
    const input = h('input', { type: 'number', step: 0.01, min: 0, max: 1, value: item.position[axis], 'aria-label': t(`field.${axis}`), onInput: () => edit((asset) => setPath(asset, `${path}.position.${axis}`, Number(input.value) || 0), { coalesce: `${path}.${axis}` }) });
    return input;
  };
  const rotationInput = rotation ? h('input', { type: 'number', step: 1, value: item.rotation, 'aria-label': t('field.rotation'), onInput: () => edit((asset) => setPath(asset, `${path}.rotation`, Number(rotationInput.value) || 0), { coalesce: `${path}.r` }) }) : null;
  const selected = state.selection?.kind === kind && state.selection.id === item.id;
  return h('li', { class: `point-row${selected ? ' is-selected' : ''}` },
    h('div', { class: 'point-fields' }, idInput, coordinate('x'), coordinate('y'), rotationInput),
    equip ? selectControl(assetOptions(equip), item.equipped_asset_id || '', (value) => edit((asset) => setPath(asset, `${path}.equipped_asset_id`, value || null), { source: 'structure' }), { placeholder: t('slot.empty') }) : null,
    h('div', { class: 'point-actions' },
      iconButton('eye', 'common.show_on_canvas', () => { state.selection = { kind, id: item.id }; emit('view'); renderPanel(); }),
      iconButton('trash', 'common.remove_named', () => edit((asset) => getPath(asset, basePath).splice(index, 1), { source: 'structure' }), { params: { name: item.id } })));
}

function pointList(path, { rotation = false, equip = null, kind, defaults }) {
  const items = getPath(state.asset, path) || [];
  return [
    items.length ? h('ul', { class: 'points' }, items.map((item, index) => pointRow(path, item, index, { rotation, equip, kind }))) : h('p', { class: 'muted', text: t('common.none_yet') }),
    button('common.add', () => edit((asset) => {
      const list = getPath(asset, path) || [];
      setPath(asset, path, list);
      const taken = list.map((entry) => entry.id);
      const id = defaults.find((candidate) => !taken.includes(candidate)) || `${kind}-${list.length + 1}`;
      list.push(rotation ? { id, position: { x: 0.5, y: 0.5 }, rotation: 0 } : { id, position: { x: 0.5, y: 0.5 }, equipped_asset_id: null });
    }, { source: 'structure' }), { iconName: 'plus' }),
  ];
}

function rectFields(path, labelKey) {
  const rect = getPath(state.asset, path);
  if (!rect) return button('common.add_named', () => edit((asset) => setPath(asset, path, { x: 0, y: 0, width: 1, height: 1 }), { source: 'structure' }), { iconName: 'plus', params: { name: t(labelKey) } });
  return h('div', { class: 'field' }, h('span', { class: 'label', text: t(labelKey) }),
    h('div', { class: 'field-row' }, ['x', 'y', 'width', 'height'].map((key) => numberField(`${path}.${key}`, `field.${key}`))),
    button('common.remove_named', () => edit((asset) => setPath(asset, path, null), { source: 'structure' }), { kind: 'ghost', params: { name: t(labelKey) } }));
}

function variantsGroup() {
  const asset = state.asset;
  const statuses = state.meta.statuses.map((status) => ({ value: status, label: t(`status.${status}`) }));
  return group('variants.title', [
    h('p', { class: 'hint', text: t('variants.hint') }),
    asset.variants.map((variant, index) => {
      const path = `variants.${index}`;
      const json = h('textarea', { rows: 4, class: 'mono', value: JSON.stringify(variant.overrides || {}, null, 2), spellcheck: 'false' });
      const jsonField = wrap(t('variants.overrides'), json, { hint: t('variants.overrides_hint') });
      json.addEventListener('change', () => {
        try {
          const parsed = JSON.parse(json.value || '{}');
          if (typeof parsed !== 'object' || Array.isArray(parsed) || parsed === null) throw new Error('not an object');
          json.removeAttribute('aria-invalid');
          edit((draft) => setPath(draft, `${path}.overrides`, parsed), { source: 'structure' });
        } catch { json.setAttribute('aria-invalid', 'true'); }
      });
      return h('div', { class: 'card' },
        textField(`${path}.name`, 'field.name'),
        wrap(t('field.status'), selectControl(statuses, variant.status, (value) => edit((draft) => setPath(draft, `${path}.status`, value), { source: 'structure' }))),
        jsonField,
        h('div', { class: 'btn-row' },
          button('variants.set_reference', async () => {
            const file = await pickFile();
            if (file) edit((draft) => { const images = draft.variants[index].reference_images.filter((image) => image.view !== state.view); images.push({ view: state.view, file }); draft.variants[index].reference_images = images; }, { source: 'structure' });
          }, { iconName: 'image', params: { view: t(`view.${state.view}`) } }),
          button('common.remove', () => edit((draft) => draft.variants.splice(index, 1), { source: 'structure' }), { kind: 'ghost', iconName: 'trash' })));
    }),
    button('variants.add', () => edit((draft) => draft.variants.push({ id: crypto.randomUUID(), parent_asset_id: draft.id, name: t('variants.default_name', { n: draft.variants.length + 1 }), overrides: {}, reference_images: [], prompt: '', seed: null, status: 'draft', created_at: new Date().toISOString() }), { source: 'structure' }), { iconName: 'plus' }),
  ]);
}

function componentsPanel() {
  const meta = typeMeta();
  const name = uid('component');
  const sections = [
    group('components.locks', [
      h('p', { class: 'hint', text: t('components.locks_hint') }),
      h('ul', { class: 'rows' }, meta.components.map((key) => {
        const id = uid('c');
        return h('li', { class: `row${state.component === key ? ' is-selected' : ''}` },
          h('div', { class: 'choice' },
            h('input', { type: 'radio', id, name, checked: state.component === key, onChange: () => { state.component = key; emit('view'); renderPanel(); } }),
            h('label', { for: id }, t(`component.${key}`), state.component === key ? h('span', { class: 'badge', text: t('components.current') }) : null)),
          lockToggle(key));
      })),
    ]),
  ];
  if (can('body')) {
    sections.push(group('components.body', [
      textField('character.archetype', 'field.archetype'),
      textField('character.proportions', 'field.proportions'),
      h('div', { class: 'field-row' }, numberField('character.height_units', 'field.height', { min: 0.1 }), textField('character.scale_unit', 'field.scale_unit')),
      textField('character.rig', 'field.rig'),
      textField('character.silhouette_notes', 'field.silhouette_notes', { multiline: true }),
      rectFields('character.body_bounds', 'field.body_bounds'),
    ], { lock: 'silhouette' }));
  }
  if (can('face')) {
    sections.push(group('components.face', [
      textField('character.skin', 'field.skin'),
      textField('character.hair', 'field.hair'),
      textField('character.facial_features', 'field.facial_features'),
      listField('character.expression_set', 'field.expression_set'),
      listField('character.identity_locks', 'field.identity_locks'),
    ], { lock: 'identity' }));
  }
  if (can('outfit')) sections.push(group('components.outfit', pointList('character.outfit_slots', { kind: 'slot', defaults: ['torso', 'legs', 'feet'], equip: (view) => view.asset.type === 'outfit' }), { lock: 'outfit' }));
  if (can('accessory')) sections.push(group('components.accessory', pointList('character.accessory_slots', { kind: 'slot', defaults: ['head', 'back'], equip: (view) => view.asset.type === 'accessory' }), { lock: 'outfit' }));
  if (can('body')) sections.push(group('components.hands', pointList('character.hand_slots', { kind: 'slot', defaults: ['right-hand', 'left-hand'] }), { lock: 'anchors' }));
  if (can('material')) {
    sections.push(group('components.geometry', [
      textField('item.category', 'field.category'),
      h('div', { class: 'field-row' }, numberField('item.dimensions.width', 'field.width', { min: 0 }), numberField('item.dimensions.height', 'field.height', { min: 0 }), numberField('item.dimensions.depth', 'field.depth', { min: 0 })),
      h('div', { class: 'field-row' }, textField('item.scale_unit', 'field.scale_unit'), numberField('item.default_orientation', 'field.orientation', { step: 1 })),
      rectFields('item.bounding_box', 'field.bounding_box'),
      rectFields('item.collision_bounds', 'field.collision_bounds'),
      textField('item.silhouette_notes', 'field.silhouette_notes', { multiline: true }),
    ], { lock: 'item_geometry' }));
    sections.push(group('components.material', [textField('item.material', 'field.material'), listField('item.color_variants', 'field.color_variants')], { lock: 'material' }));
  }
  if (can('anchors')) {
    const pivot = state.asset.item?.pivot;
    sections.push(group('components.anchors', [
      h('div', { class: 'field' }, h('span', { class: 'label', text: t('field.pivot') }),
        pivot ? h('div', { class: 'field-row' }, numberField('item.pivot.x', 'field.x', { min: 0, max: 1 }), numberField('item.pivot.y', 'field.y', { min: 0, max: 1 }))
          : button('components.add_pivot', () => edit((asset) => { asset.item.pivot = { x: 0.5, y: 1 }; }, { source: 'structure' }), { iconName: 'plus' }),
        issuesFor('item.pivot').map((issue) => h('p', { class: 'field-issue is-error' }, icon('error', 16), h('span', { text: t(`issue.${issue.code}`, { detail: issue.detail }) })))),
      h('h4', { text: t('components.grips') }),
      pointList('item.grip_anchors', { rotation: true, kind: 'anchor', defaults: state.meta.grips }),
      issuesFor('item.grip_anchors').map((issue) => h('p', { class: 'field-issue is-error' }, icon('error', 16), h('span', { text: t(`issue.${issue.code}`, { detail: issue.detail }) }))),
      h('h4', { text: t('components.attachment_anchors') }),
      pointList('item.attachment_anchors', { rotation: true, kind: 'anchor', defaults: ['top', 'base', 'center'] }),
    ], { lock: 'anchors' }));
  }
  if (can('states')) sections.push(group('components.states', [listField('item.state_variants', 'field.state_variants', { hint: t('hint.states') })], { lock: 'material' }));
  return sections;
}

function appearancePanel() {
  const asset = state.asset;
  return [
    group('appearance.palette', [
      asset.palette.length ? h('ul', { class: 'swatches' }, asset.palette.map((color, index) => {
        const valid = /^#[0-9a-fA-F]{6}$/.test(color);
        const picker = h('input', { type: 'color', value: valid ? color : '#888888', 'aria-label': t('appearance.color_n', { n: index + 1 }), onInput: () => edit((draft) => { draft.palette[index] = picker.value; }, { coalesce: `palette.${index}` }) });
        return h('li', {}, picker, h('code', { text: color }), iconButton('trash', 'common.remove_named', () => edit((draft) => draft.palette.splice(index, 1), { source: 'structure' }), { params: { name: color } }));
      })) : h('p', { class: 'muted', text: t('common.none_yet') }),
      button('appearance.add_color', () => edit((draft) => draft.palette.push('#0f766e'), { source: 'structure' }), { iconName: 'plus' }),
    ], { lock: 'palette' }),
    group('appearance.style', [
      textField('consistency.visual_style', 'field.visual_style'),
      listField('consistency.preferred_descriptors', 'field.preferred_descriptors'),
      listField('consistency.forbidden_descriptors', 'field.forbidden_descriptors'),
      listField('consistency.negative_constraints', 'field.negative_constraints'),
    ], { lock: 'style' }),
    group('appearance.shape', [
      textField('consistency.shape_language', 'field.shape_language'),
      textField('consistency.proportions', 'field.proportions'),
      listField('consistency.materials', 'field.materials'),
    ], { lock: 'silhouette' }),
    group('appearance.identity', [listField('consistency.immutable_identity_traits', 'field.identity_traits', { hint: t('hint.identity_traits') })], { lock: 'identity' }),
  ];
}

function poseAdvanced() {
  return fold('motion.advanced', [
    state.asset.character ? group('pose.character', [listField('character.allowed_poses', 'field.allowed_poses', { hint: t('hint.poses') })], { lock: 'pose' }) : null,
    state.asset.item ? group('pose.item', [listField('item.compatible_rigs', 'field.compatible_rigs', { hint: t('hint.empty_means_any') }), listField('item.compatible_poses', 'field.compatible_poses', { hint: t('hint.empty_means_any') })], { lock: 'pose' }) : null,
    group('pose.compatibility', [listField('compatibility.rigs', 'field.rigs'), listField('compatibility.poses', 'field.poses'), listField('compatibility.slots', 'field.slots')]),
    group('pose.stage', [h('p', { class: 'hint', text: t('pose.stage_hint') }), button('mode.stage', () => run('mode.set', 'stage'), { iconName: 'stage' })]),
  ]);
}

const attachDraft = { item: '', slot: '', anchor: '' };

function relationsPanel() {
  const asset = state.asset;
  const sections = [];
  if (asset.character) {
    const items = state.catalog.filter((view) => view.asset.item && view.asset.id !== asset.id);
    const picked = items.find((view) => view.asset.id === attachDraft.item)?.asset;
    const slots = [...asset.character.hand_slots, ...asset.character.outfit_slots, ...asset.character.accessory_slots].map((slot) => ({ value: slot.id, label: tOr(`slot.${slot.id}`, slot.id) }));
    const anchors = picked ? [...picked.item.grip_anchors, ...picked.item.attachment_anchors].map((anchor) => ({ value: anchor.id, label: tOr(`slot.${anchor.id}`, anchor.id) })) : [];
    if (!slots.some((slot) => slot.value === attachDraft.slot)) attachDraft.slot = slots[0]?.value || '';
    if (!anchors.some((anchor) => anchor.value === attachDraft.anchor)) attachDraft.anchor = anchors.find((anchor) => anchor.value === attachDraft.slot)?.value || anchors[0]?.value || '';

    sections.push(group('relations.attachments', [
      asset.attachments.length ? asset.attachments.map((attachment, index) => {
        const item = state.catalog.find((view) => view.asset.id === attachment.item_asset_id)?.asset;
        const path = `attachments.${index}.offset`;
        return h('div', { class: 'card' },
          h('div', { class: 'card-head' },
            h('strong', { text: item?.name || t('relations.missing_item') }),
            h('span', { class: 'muted', text: t('relations.fit', { slot: tOr(`slot.${attachment.slot}`, attachment.slot), anchor: tOr(`slot.${attachment.anchor}`, attachment.anchor) }) }),
            attachment.clipping ? h('span', { class: 'badge badge-warn' }, icon('warn', 14), t('relations.clipping')) : null),
          h('div', { class: 'field-row' }, numberField(`${path}.x`, 'field.offset_x'), numberField(`${path}.y`, 'field.offset_y')),
          h('div', { class: 'field-row' }, numberField(`${path}.rotation`, 'field.rotation', { step: 1 }), numberField(`${path}.scale`, 'field.scale', { min: 0.05, step: 0.05 })),
          button('relations.detach', () => run('relation.detach', attachment.id), { kind: 'ghost', iconName: 'trash' }));
      }) : h('p', { class: 'muted', text: t('relations.none') }),
    ]));
    sections.push(group('relations.attach', items.length ? [
      wrap(t('relations.item'), selectControl(items.map((view) => ({ value: view.asset.id, label: view.asset.name })), attachDraft.item, (value) => { attachDraft.item = value; renderPanel(); }, { placeholder: t('relations.choose_item') })),
      wrap(t('relations.slot'), selectControl(slots, attachDraft.slot, (value) => { attachDraft.slot = value; })),
      picked ? (anchors.length
        ? wrap(t('relations.anchor'), selectControl(anchors, attachDraft.anchor, (value) => { attachDraft.anchor = value; }))
        : h('p', { class: 'field-issue is-error' }, icon('error', 16), h('span', { text: t('relations.item_has_no_anchor') }))) : null,
      button('relations.attach_action', () => run('relation.attach', { item_asset_id: attachDraft.item, slot: attachDraft.slot, anchor: attachDraft.anchor }), { kind: 'primary', iconName: 'relations', disabled: !picked || !anchors.length }),
    ] : [h('p', { class: 'muted', text: t('relations.no_items') })]));
  }
  sections.push(group('relations.links', [
    selectField('style_guide_id', 'relations.style_guide', assetOptions(() => true), { placeholder: t('common.none'), nullable: true }),
    selectField('parent_asset_id', 'relations.parent', assetOptions((view) => view.asset.type === asset.type), { placeholder: t('common.none'), nullable: true }),
  ]));
  const unresolved = new Set(state.issues.filter((issue) => issue.code === 'dependency_unresolved').map((issue) => issue.detail));
  sections.push(group('relations.dependencies', [
    asset.dependencies.length ? h('ul', { class: 'rows' }, asset.dependencies.map((dependency) => {
      const target = state.catalog.find((view) => view.asset.id === dependency.asset_id)?.asset;
      return h('li', { class: 'row' },
        h('span', { class: 'row-main' }, h('strong', { text: target?.name || dependency.asset_id }), h('span', { class: 'muted', text: t('relations.dependency', { kind: t(`relation.${dependency.kind}`), version: dependency.version }) })),
        unresolved.has(dependency.asset_id) ? h('span', { class: 'badge badge-error' }, icon('error', 14), t('relations.unresolved')) : null);
    })) : h('p', { class: 'muted', text: t('relations.no_dependencies') }),
  ]));
  return sections;
}

function filesPanel() {
  const asset = state.asset;
  const setView = async (view) => {
    const file = await pickFile();
    if (file) edit((draft) => { draft.reference_images = draft.reference_images.filter((image) => image.view !== view); draft.reference_images.push({ view, file }); if (!draft.thumbnail) draft.thumbnail = file; }, { source: 'structure' });
  };
  return [
    group('files.references', [
      h('p', { class: 'hint', text: t('files.references_hint') }),
      h('ul', { class: 'view-grid' }, state.meta.views.map((view) => {
        const image = asset.reference_images.find((entry) => entry.view === view);
        const label = t(`view.${view}`);
        return h('li', { class: `view-slot${state.view === view ? ' is-selected' : ''}` },
          h('button', { class: 'view-thumb', type: 'button', 'aria-label': t('files.show_view', { view: label }), 'aria-pressed': String(state.view === view), onClick: () => run('view.set', view) },
            image ? h('img', { src: mediaUrl(image.file), alt: '', loading: 'lazy' }) : h('span', { class: 'view-empty' }, icon('image', 22))),
          h('span', { class: 'view-name' }, label, image ? null : h('span', { class: 'muted', text: ` ${t('files.missing')}` })),
          h('div', { class: 'btn-row' },
            iconButton('export', 'files.upload_view', () => setView(view), { params: { view: label } }),
            image ? iconButton('trash', 'files.remove_view', () => edit((draft) => { draft.reference_images = draft.reference_images.filter((entry) => entry.view !== view); }, { source: 'structure' }), { params: { view: label } }) : null));
      })),
    ], { lock: 'images' }),
    group('files.thumbnail', [
      asset.thumbnail ? h('div', { class: 'row' }, h('img', { class: 'thumb', src: mediaUrl(asset.thumbnail), alt: t('files.thumbnail_alt', { name: asset.name }), width: 56, height: 56 }), h('span', { class: 'row-main muted', text: asset.thumbnail.name })) : h('p', { class: 'muted', text: t('files.no_thumbnail') }),
      h('div', { class: 'btn-row' },
        button('files.upload', async () => { const file = await pickFile(); if (file) edit((draft) => { draft.thumbnail = file; }, { source: 'structure' }); }, { iconName: 'export' }),
        asset.reference_images.length ? button('files.use_front', () => edit((draft) => { draft.thumbnail = (draft.reference_images.find((image) => image.view === 'front') || draft.reference_images[0]).file; }, { source: 'structure' })) : null),
    ]),
    group('files.sources', [
      h('p', { class: 'hint', text: t('files.limits', { size: Math.round(state.meta.media.max_bytes / 1048576) }) }),
      asset.files.length ? h('ul', { class: 'rows' }, asset.files.map((file, index) => h('li', { class: 'row' },
        h('img', { class: 'thumb', src: mediaUrl(file), alt: '', width: 40, height: 40 }),
        h('span', { class: 'row-main' }, h('strong', { text: file.name }), h('span', { class: 'muted', text: `${file.mime} · ${Math.ceil(file.size / 1024)} KB` })),
        iconButton('trash', 'common.remove_named', () => edit((draft) => draft.files.splice(index, 1), { source: 'structure' }), { params: { name: file.name } })))) : h('p', { class: 'muted', text: t('common.none_yet') }),
      button('files.add', async () => { const file = await pickFile(); if (file) edit((draft) => draft.files.push(file), { source: 'structure' }); }, { iconName: 'plus' }),
    ]),
  ];
}

function tagEditor(path, labelKey, { system }) {
  const tags = getPath(state.asset, path);
  const derived = (tag) => system && /^(type|status|source):/.test(tag);
  const listId = uid('tags');
  const datalist = h('datalist', { id: listId });
  const input = h('input', { type: 'text', autocomplete: 'off', list: system ? listId : null, placeholder: system ? 'namespace:value' : '' });
  const add = () => {
    const value = input.value.trim();
    if (!value) return;
    edit((asset) => { if (!getPath(asset, path).includes(value)) getPath(asset, path).push(value); }, { source: 'structure' });
  };
  let timer = null;
  input.addEventListener('input', () => {
    if (!system) return;
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const { tags: suggestions } = await api.get('/tags', { q: input.value });
      datalist.replaceChildren(...suggestions.map((tag) => h('option', { value: tag })));
    }, 150);
  });
  input.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); add(); } });
  const control = h('div', { class: 'tag-input' }, input, datalist, iconButton('plus', 'tags.add', add, { kind: 'secondary' }));
  return h('div', { class: 'field' },
    h('label', { for: (input.id = uid('f')), text: t(labelKey) }),
    h('ul', { class: 'chips' }, tags.map((tag) => h('li', { class: `chip${derived(tag) ? ' is-derived' : ''}` },
      h('span', { text: tag }),
      derived(tag) ? null : h('button', { type: 'button', class: 'chip-remove', 'aria-label': t('common.remove_named', { name: tag }), onClick: () => edit((asset) => setPath(asset, path, getPath(asset, path).filter((entry) => entry !== tag)), { source: 'structure' }) }, icon('x', 14))))),
    control,
    h('p', { class: 'hint', text: t(system ? 'tags.system_hint' : 'tags.free_hint', { namespaces: state.meta.namespaces.join(', ') }) }),
    issuesFor(path).map((issue) => h('p', { class: 'field-issue is-error' }, icon('error', 16), h('span', { text: t(`issue.${issue.code}`, { detail: issue.detail }) }))));
}

function metadataPanel() {
  const asset = state.asset;
  const statuses = state.meta.statuses.map((status) => ({ value: status, label: t(`status.${status}`) }));
  return [
    group('metadata.identity', [
      textField('name', 'field.name'),
      textField('slug', 'field.slug', { hint: t('hint.slug') }),
      textField('description', 'field.description', { multiline: true, hint: t('hint.description') }),
      selectField('status', 'field.status', statuses),
      textField('license', 'field.license', { hint: t('hint.license') }),
      textField('author', 'field.author'),
    ]),
    group('metadata.tags', [tagEditor('tags', 'tags.system', { system: true }), tagEditor('free_tags', 'tags.free', { system: false })]),
    group('metadata.provenance', [
      h('dl', { class: 'facts' },
        h('dt', { text: t('field.id') }), h('dd', {}, h('code', { text: asset.id })),
        h('dt', { text: t('field.version') }), h('dd', { text: String(asset.version) }),
        h('dt', { text: t('field.source') }), h('dd', { text: t(`source.${asset.source}`) }),
        h('dt', { text: t('field.created') }), h('dd', { text: new Date(asset.created_at).toLocaleString(language()) }),
        h('dt', { text: t('field.updated') }), h('dd', { text: new Date(asset.updated_at).toLocaleString(language()) }),
        asset.model_provider_metadata ? [h('dt', { text: t('field.model') }), h('dd', { text: `${asset.model_provider_metadata.provider} / ${asset.model_provider_metadata.model}` })] : null),
      numberField('seed', 'generate.seed', { step: 1, min: 0, nullable: true }),
      textField('negative_prompt', 'generate.negative'),
      asset.prompt_history.length ? h('details', {}, h('summary', { text: t('metadata.prompts', { count: asset.prompt_history.length }) }),
        h('ol', { class: 'prompts' }, asset.prompt_history.map((record) => h('li', {}, h('strong', { text: record.prompt || t('common.empty') }), h('span', { class: 'muted', text: ` · ${t('generate.seed')} ${record.seed} · ${record.model}` }), h('pre', { class: 'mono', text: record.composed_prompt }))))) : null,
    ]),
    group('metadata.history', [
      state.history.length ? h('ul', { class: 'rows' }, state.history.map((snapshot) => h('li', { class: 'row' },
        h('span', { class: 'row-main' }, h('strong', { text: t('metadata.version_n', { n: snapshot.version }) }), h('span', { class: 'muted', text: `${t(`reason.${snapshot.reason}`)} · ${new Date(snapshot.created_at).toLocaleString(language())}` })),
        button('metadata.diff', () => run('history.diff', snapshot)),
        button('common.restore', () => run('history.restore', snapshot), { kind: 'ghost' })))) : h('p', { class: 'muted', text: t('metadata.no_history') }),
    ]),
    group('metadata.danger', [button('metadata.delete', () => run('asset.delete'), { kind: 'danger', iconName: 'trash' })]),
  ];
}

/** Where a quality-gate issue is fixed: the tab, and the fold to open inside "Files". */
function placeOf(field) {
  if (field.startsWith('character.look.wear')) return { rail: 'wear' };
  if (field.startsWith('character.look.pose') || field.startsWith('character.look.motion')) return { rail: 'motion' };
  if (field.startsWith('model')) return { rail: 'shape' };
  if (field.startsWith('character.look')) return { rail: 'face' };
  const head = field.split('.')[0];
  const foldFor = { attachments: 'files.fold_relations', dependencies: 'files.fold_relations', variants: 'variants.title', files: 'files.fold_images', thumbnail: 'files.fold_images', reference_images: 'files.fold_images', character: 'files.fold_components', item: 'files.fold_components', palette: 'files.fold_style', consistency: 'files.fold_style', prompt_history: 'files.fold_generate', seed: 'files.fold_system' };
  return { rail: 'files', fold: foldFor[head] };
}

function validatePanel() {
  const errors = state.issues.filter((issue) => issue.severity === 'error');
  const warnings = state.issues.filter((issue) => issue.severity === 'warning');
  const list = (issues, kind) => h('ul', { class: 'issues' }, issues.map((issue) => {
    const place = placeOf(issue.field);
    return h('li', { class: `issue is-${kind}` },
      icon(kind === 'error' ? 'error' : 'warn', 18),
      h('span', { class: 'row-main' }, h('strong', { text: t(`issue.${issue.code}`, { detail: issue.detail }) }), h('span', { class: 'muted', text: issue.field })),
      button('validate.go', () => { if (place.fold) state.folds.add(place.fold); run('rail.set', place.rail); }, { kind: 'ghost', params: { section: t(`rail.${place.rail}`) } }));
  }));
  return [
    h('h2', { class: 'panel-title', id: 'panel-title', text: t('rail.validate') }),
    h('div', { class: `gate ${errors.length ? 'is-blocked' : 'is-clear'}`, role: 'status' },
      icon(errors.length ? 'error' : 'check', 22),
      h('div', {}, h('strong', { text: t(errors.length ? 'validate.blocked' : 'validate.clear') }), h('p', { text: t('validate.counts', { errors: errors.length, warnings: warnings.length }) }))),
    h('div', { class: 'btn-row' },
      button('validate.run', () => run('validate'), { iconName: 'validate' }),
      button('validate.publish', () => run('asset.publish'), { kind: 'primary', disabled: errors.length > 0 }),
      button('header.export', () => run('export'), { iconName: 'export', disabled: errors.length > 0 })),
    errors.length ? group('validate.errors', [list(errors, 'error')]) : null,
    warnings.length ? group('validate.warnings', [list(warnings, 'warning')]) : null,
    !state.issues.length ? h('p', { class: 'muted', text: t('validate.nothing') }) : null,
  ];
}

/** "Files": the asset's name and tags first, then everything less common behind folds. */
function filesTab() {
  const asset = state.asset;
  const [identity, tags, provenance, history, danger] = metadataPanel();
  const meta = state.meta;
  return [
    h('h2', { class: 'panel-title', id: 'panel-title', text: t('rail.files') }),
    identity,
    tags,
    group('files.share', [
      h('p', { class: 'hint', text: t('files.share_hint') }),
      h('div', { class: 'btn-row' },
        button('header.save', () => run('save'), { kind: 'primary', iconName: 'save' }),
        button('header.export', () => run('export'), { iconName: 'export' }),
        can('variants') ? button('header.compare', () => run('compare'), { iconName: 'compare', disabled: !asset.variants.length }) : null),
    ]),
    history,
    can('variants') ? fold('variants.title', variantsGroup()) : null,
    fold('files.fold_images', filesPanel()),
    fold('files.fold_relations', relationsPanel()),
    fold('files.fold_components', componentsPanel()),
    fold('files.fold_style', appearancePanel()),
    fold('files.fold_generate', generatePanel()),
    fold('files.fold_system', [
      provenance,
      group('files.system', [h('dl', { class: 'facts' },
        h('dt', { text: t('system.schema') }), h('dd', { text: String(meta.schema_version) }),
        h('dt', { text: t('system.api') }), h('dd', { text: meta.api_version }),
        h('dt', { text: t('system.export_template') }), h('dd', { text: String(meta.export_template_version) }),
        lastRequest.correlationId ? [h('dt', { text: t('system.request') }), h('dd', {}, h('code', { text: lastRequest.correlationId }))] : null)]),
    ]),
    danger,
  ];
}

const PANELS = { library: () => libraryTab(() => [recipeFold(), libraryExtras()]), wear: wearTab, motion: () => motionTab(poseAdvanced), face: faceTab, shape: shapePanel, files: filesTab, validate: validatePanel };
const NEEDS_ASSET = ['shape', 'files', 'validate'];

export function renderPanel() {
  if (state.mode !== 'assets') return;
  const root = document.getElementById('panel');
  const scroll = root.scrollTop;
  // Keep the caret in a search box and the focused tile across the rebuild.
  const active = root.contains(document.activeElement) ? document.activeElement : null;
  const caret = active?.dataset?.search ? [active.selectionStart, active.selectionEnd] : null;
  const tileId = active?.dataset?.tile;
  clear(root);
  root.setAttribute('aria-labelledby', 'panel-title');
  root.dataset.rail = state.rail;
  if (NEEDS_ASSET.includes(state.rail) && !state.asset) {
    add(root, h('h2', { class: 'panel-title', id: 'panel-title', text: t(`rail.${state.rail}`) }),
      empty('empty.no_asset', 'empty.no_asset_body', button('rail.library', () => run('rail.set', 'library'), { kind: 'primary' })));
    return;
  }
  add(root, h('div', { class: 'panel-body' }, PANELS[state.rail]()));
  root.scrollTop = scroll;
  if (caret) {
    const input = root.querySelector('[data-search]');
    input?.focus();
    input?.setSelectionRange(...caret);
  } else if (tileId) {
    root.querySelector(`[data-tile="${CSS.escape(tileId)}"]`)?.focus();
  }
}

export function initPanels() {
  on(['rail', 'mode', 'lang', 'history', 'stages', 'candidates', 'panel'], renderPanel);
  on('assets', () => {
    const root = document.getElementById('panel');
    // A search box may be rebuilt (its caret is restored); any other field being typed in may not.
    if (!hasFocusWithin(root) || document.activeElement?.dataset?.search) renderPanel();
  });
  // Typing must not rebuild the form under the caret; structural edits and loads do.
  on('asset', ({ source }) => {
    const typing = hasFocusWithin(document.getElementById('panel'));
    if (source === 'edit' || (source === 'server' && typing)) return;
    renderPanel();
  });
}
