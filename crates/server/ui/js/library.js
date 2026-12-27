// Right panel: the library catalogue (search, filters, tabs, cards) and the contextual
// inspector. Cards are the drag source for the Stage.

import { h, clear, drag, uid, hasFocusWithin, add } from './dom.js';
import { icon } from './icons.js';
import { t, tOr } from './i18n.js';
import { mediaUrl } from './api.js';
import { state, on, run, refreshLibrary } from './store.js';
import { assetArt, subjectOf } from './wardrobe.js';

let searchTimer = null;
let stageInspector = null;

/** The stage module provides the inspector content while in stage mode. */
export function setStageInspector(render) {
  stageInspector = render;
}

function statusBadge(status) {
  const iconName = { draft: 'info', review: 'eye', approved: 'check', archived: 'files' }[status];
  return h('span', { class: `badge badge-status is-${status}` }, icon(iconName, 14), t(`status.${status}`));
}

function thumbnail(asset, size = 64) {
  // An asset with a figure or a model is drawn from it, so a card always shows what the stage will.
  if (subjectOf(asset)) return h('span', { class: 'card-thumb card-thumb-live', style: { width: `${size}px`, height: `${size}px` } }, assetArt(asset));
  const file = asset.thumbnail || asset.reference_images[0]?.file;
  return file
    ? h('img', { class: 'card-thumb', src: mediaUrl(file), alt: '', width: size, height: size, loading: 'lazy', draggable: 'false' })
    : h('span', { class: 'card-thumb card-thumb-empty' }, icon(asset.type === 'character' ? 'pose' : 'components', 24));
}

function card(view) {
  const asset = view.asset;
  const selected = state.mode === 'assets' && state.asset?.id === asset.id;
  const el = h('li', { class: `asset-card${selected ? ' is-selected' : ''}` },
    h('button', { class: 'asset-main', type: 'button', 'aria-pressed': String(selected), 'aria-label': t('library.open_asset', { name: asset.name }) },
      thumbnail(asset),
      h('span', { class: 'asset-text' },
        h('span', { class: 'asset-name', text: asset.name }),
        h('span', { class: 'asset-meta', text: t('library.card_meta', { type: t(`type.${asset.type}`), version: asset.version }) }),
        h('span', { class: 'asset-badges' }, statusBadge(asset.status), asset.template ? h('span', { class: 'badge', text: t('library.template_badge') }) : null)),
      selected ? h('span', { class: 'selected-mark' }, icon('check', 16), h('span', { class: 'sr-only', text: t('common.selected') })) : null),
    state.mode === 'stage' ? h('button', { class: 'btn btn-icon btn-secondary', type: 'button', 'aria-label': t('stage.add_asset', { name: asset.name }), title: t('stage.add_asset', { name: asset.name }), onClick: () => run('stage.drop', { assetId: asset.id }) }, icon('plus', 18)) : null);
  const main = el.querySelector('.asset-main');
  // One gesture for mouse and touch: a tap opens, a drag (in Stage mode) carries the asset onto the stage.
  let ghost = null;
  let dragged = false;
  drag(main, {
    move: (event) => {
      if (state.mode !== 'stage') return;
      if (!ghost) {
        ghost = h('div', { class: 'drag-ghost' }, thumbnail(asset, 48), h('span', { text: asset.name }));
        document.body.append(ghost);
      }
      ghost.style.setProperty('transform', `translate(${event.clientX + 12}px, ${event.clientY + 12}px)`);
    },
    end: (event, context, moved) => {
      ghost?.remove();
      ghost = null;
      dragged = moved; // the click that follows a drag must not count as a tap
      if (moved && state.mode === 'stage') run('stage.drop', { assetId: asset.id, clientX: event.clientX, clientY: event.clientY });
    },
  });
  main.addEventListener('click', () => {
    if (dragged) { dragged = false; return; }
    if (state.mode === 'assets') run('asset.open', asset.id); else run('stage.drop', { assetId: asset.id });
  });
  return el;
}

function variantCards() {
  const rows = [];
  for (const view of state.assets) {
    for (const variant of view.asset.variants) {
      const file = variant.reference_images[0]?.file || view.asset.thumbnail;
      rows.push(h('li', { class: 'asset-card' },
        h('button', { class: 'asset-main', type: 'button', onClick: () => run('variant.open', { assetId: view.asset.id, variantId: variant.id }) },
          file ? h('img', { class: 'card-thumb', src: mediaUrl(file), alt: '', width: 64, height: 64, loading: 'lazy' }) : h('span', { class: 'card-thumb card-thumb-empty' }, icon('compare', 24)),
          h('span', { class: 'asset-text' },
            h('span', { class: 'asset-name', text: variant.name }),
            h('span', { class: 'asset-meta', text: t('library.variant_of', { name: view.asset.name }) }),
            h('span', { class: 'asset-badges' }, statusBadge(variant.status))))));
    }
  }
  return rows;
}

function results() {
  if (state.libraryState === 'loading') {
    return h('ul', { class: 'asset-list', 'aria-busy': 'true', 'aria-label': t('library.loading') }, [0, 1, 2, 3].map(() => h('li', { class: 'asset-card skeleton' }, h('span', { class: 'card-thumb' }), h('span', { class: 'asset-text' }, h('span', { class: 'bar' }), h('span', { class: 'bar bar-short' })))));
  }
  if (state.libraryState === 'error') {
    return h('div', { class: 'empty', role: 'alert' }, h('span', { class: 'empty-icon is-error' }, icon('error', 22)), h('h3', { text: t('library.error') }), h('p', { text: t('library.error_body') }),
      h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => refreshLibrary() }, t('common.retry')));
  }
  const cards = state.filter.tab === 'variants' ? variantCards() : state.assets.map(card);
  if (!cards.length) {
    const filtered = Object.entries(state.filter).some(([key, value]) => key !== 'tab' && value) || state.filter.tab !== 'all';
    return h('div', { class: 'empty' }, h('span', { class: 'empty-icon' }, icon('search', 22)),
      h('h3', { text: t(filtered ? 'library.no_match' : 'library.empty') }), h('p', { text: t(filtered ? 'library.no_match_body' : 'library.empty_body') }),
      filtered ? h('button', { class: 'btn btn-secondary', type: 'button', onClick: () => run('library.clear') }, t('library.clear')) : h('button', { class: 'btn btn-primary', type: 'button', onClick: () => run('rail.set', 'library') }, t('library.create')));
  }
  return h('ul', { class: 'asset-list' }, cards);
}

function filters() {
  const set = (key) => (event) => { state.filter[key] = event.target.value; scheduleSearch(); };
  const select = (key, labelKey, values, labelFor) => {
    const id = uid('filter');
    return h('div', { class: 'field' }, h('label', { for: id, text: t(labelKey) }),
      h('select', { id, onChange: (event) => { state.filter[key] = event.target.value; refreshLibrary(); } },
        h('option', { value: '', text: t('library.any') }), values.map((value) => h('option', { value, text: labelFor(value), selected: state.filter[key] === value }))));
  };
  const text = (key, labelKey, placeholder) => {
    const id = uid('filter');
    return h('div', { class: 'field' }, h('label', { for: id, text: t(labelKey) }), h('input', { id, type: 'text', value: state.filter[key], placeholder, autocomplete: 'off', onInput: set(key) }));
  };
  const active = ['type', 'status', 'style', 'license', 'rig'].filter((key) => state.filter[key]).length;
  return h('details', { class: 'filters', open: active > 0 },
    h('summary', { class: 'btn btn-ghost' }, t('library.filters'), active ? h('span', { class: 'badge', text: String(active) }) : null),
    h('div', { class: 'filters-body' },
      select('type', 'field.type', state.meta.asset_types.map((entry) => entry.type), (value) => t(`type.${value}`)),
      select('status', 'field.status', state.meta.statuses, (value) => t(`status.${value}`)),
      text('style', 'library.style', 'pixel'),
      text('license', 'field.license', 'CC-BY-4.0'),
      text('rig', 'library.compatibility', 'humanoid-v1')));
}

function scheduleSearch() {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(refreshLibrary, 220);
}

function assetInspector() {
  const asset = state.asset;
  if (!asset) return h('p', { class: 'muted', text: t('inspector.nothing') });
  const selection = state.selection;
  if (selection) {
    const pools = { anchor: [...(asset.item?.grip_anchors || []), ...(asset.item?.attachment_anchors || [])], slot: [...(asset.character?.hand_slots || []), ...(asset.character?.outfit_slots || []), ...(asset.character?.accessory_slots || [])], pivot: asset.item?.pivot ? [{ id: 'pivot', position: asset.item.pivot }] : [] };
    const point = (pools[selection.kind] || []).find((entry) => entry.id === selection.id);
    if (point) {
      return [
        h('h3', { text: t(`inspector.${selection.kind}`, { name: tOr(`slot.${point.id}`, point.id) }) }),
        h('dl', { class: 'facts' }, h('dt', { text: t('field.x') }), h('dd', { text: String(point.position.x) }), h('dt', { text: t('field.y') }), h('dd', { text: String(point.position.y) }),
          point.rotation !== undefined ? [h('dt', { text: t('field.rotation') }), h('dd', { text: `${point.rotation}°` })] : null),
        h('p', { class: 'hint', text: t('inspector.point_hint') }),
        h('button', { class: 'btn btn-ghost', type: 'button', onClick: () => run('selection.clear') }, t('inspector.deselect')),
      ];
    }
  }
  const errors = state.issues.filter((issue) => issue.severity === 'error').length;
  const warnings = state.issues.length - errors;
  return [
    h('h3', { text: asset.name }),
    h('dl', { class: 'facts' },
      h('dt', { text: t('field.type') }), h('dd', { text: t(`type.${asset.type}`) }),
      h('dt', { text: t('field.version') }), h('dd', { text: String(asset.version) }),
      h('dt', { text: t('field.status') }), h('dd', {}, statusBadge(asset.status)),
      h('dt', { text: t('inspector.gate') }), h('dd', { text: t('validate.counts', { errors, warnings }) }),
      h('dt', { text: t('inspector.locks') }), h('dd', { text: asset.locks.length ? asset.locks.map((key) => t(`component.${key}`)).join(', ') : t('common.none') }),
      state.component ? [h('dt', { text: t('components.current') }), h('dd', { text: t(`component.${state.component}`) })] : null,
      h('dt', { text: t('inspector.references') }), h('dd', { text: t('inspector.reference_count', { count: asset.reference_images.length, total: state.meta.views.length }) }),
      h('dt', { text: t('variants.title') }), h('dd', { text: String(asset.variants.length) })),
    h('ul', { class: 'chips' }, asset.tags.map((tag) => h('li', { class: 'chip is-derived' }, h('span', { text: tag })))),
  ];
}

export function renderSide() {
  const root = document.getElementById('side');
  // In the asset editor the library is a tab of the panel; this column serves the Stage.
  if (state.mode !== 'stage') { clear(root); return; }
  if (hasFocusWithin(root) && root.querySelector('.search input') === document.activeElement) {
    // Keep the search box (and its caret) while results refresh underneath it.
    root.querySelector('.asset-results').replaceChildren(results());
    root.querySelector('.inspector-body').replaceChildren(...[inspectorContent()].flat(Infinity).filter(Boolean));
    return;
  }
  clear(root);
  const searchId = uid('search');
  const tabs = ['all', 'saved', 'templates', 'variants'];
  add(root, 
    h('section', { class: 'catalog', 'aria-labelledby': 'catalog-title' },
      h('h2', { class: 'panel-title', id: 'catalog-title', text: t('library.title') }),
      state.mode === 'stage' ? h('p', { class: 'hint', text: t('stage.drag_hint') }) : null,
      h('div', { class: 'search' }, h('label', { class: 'sr-only', for: searchId, text: t('library.search') }), icon('search', 18),
        h('input', { id: searchId, type: 'search', value: state.filter.q, placeholder: t('library.search'), autocomplete: 'off', onInput: (event) => { state.filter.q = event.target.value; scheduleSearch(); } })),
      filters(),
      h('div', { class: 'tabs', role: 'tablist', 'aria-label': t('library.tabs') }, tabs.map((tab) => h('button', { class: 'tab', type: 'button', role: 'tab', 'aria-selected': String(state.filter.tab === tab), onClick: () => { state.filter.tab = tab; refreshLibrary(); } }, t(`library.tab_${tab}`)))),
      h('div', { class: 'asset-results', role: 'tabpanel' }, results())),
    h('section', { class: 'inspector', 'aria-labelledby': 'inspector-title' },
      h('h2', { class: 'panel-title', id: 'inspector-title', text: t('inspector.title') }),
      h('div', { class: 'inspector-body' }, inspectorContent())));
}

function inspectorContent() {
  return state.mode === 'stage' && stageInspector ? stageInspector() : assetInspector();
}

export function renderInspector() {
  if (state.mode !== 'stage') return;
  const body = document.querySelector('#side .inspector-body');
  if (!body) return renderSide();
  if (hasFocusWithin(body)) return;
  body.replaceChildren(...[inspectorContent()].flat(Infinity).filter(Boolean));
}

export function initLibrary() {
  on(['assets', 'mode', 'lang'], renderSide);
  on(['asset', 'view', 'issues', 'selection', 'stage', 'sim'], renderInspector);
}

export const libraryActions = {
  'library.clear': () => { Object.assign(state.filter, { q: '', type: '', status: '', style: '', license: '', rig: '', tab: 'all' }); refreshLibrary(); },
  'selection.clear': () => { state.selection = null; renderInspector(); },
};
