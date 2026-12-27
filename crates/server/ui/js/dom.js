// DOM helpers. Everything is built with createElement/textContent: no HTML strings.

const SVG_NS = 'http://www.w3.org/2000/svg';

function assign(el, props) {
  for (const [key, value] of Object.entries(props || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key === 'class') el.setAttribute('class', value);
    else if (key === 'text') el.textContent = value;
    else if (key === 'style') for (const [name, v] of Object.entries(value)) el.style.setProperty(name, v);
    else if (key === 'dataset') Object.assign(el.dataset, value);
    else if (key.startsWith('on') && typeof value === 'function') el.addEventListener(key.slice(2).toLowerCase(), value);
    else if (key === 'value' || key === 'checked' || key === 'disabled' || key === 'selected' || key === 'open') el[key] = value;
    else el.setAttribute(key, value === true ? '' : value);
  }
}

function append(el, children) {
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
}

/** HTML element: h('button', { class: 'btn', onClick }, 'Label'). */
export function h(tag, props, ...children) {
  const el = document.createElement(tag);
  assign(el, props);
  append(el, children);
  return el;
}

/** SVG element. */
export function s(tag, attrs, ...children) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key.startsWith('on') && typeof value === 'function') el.addEventListener(key.slice(2).toLowerCase(), value);
    else if (key === 'text') el.textContent = value;
    else el.setAttribute(key, value);
  }
  append(el, children);
  return el;
}

/** Appends children to an existing node, skipping null/false and flattening arrays. */
export function add(parent, ...children) {
  append(parent, children);
  return parent;
}

export function clear(el) {
  el.replaceChildren();
  return el;
}

export const $ = (selector, root = document) => root.querySelector(selector);

let ids = 0;
export const uid = (prefix = 'id') => `${prefix}-${++ids}`;

/** True while the user is typing inside `root`, so a re-render would steal the caret. */
export function hasFocusWithin(root) {
  const active = document.activeElement;
  return !!active && root.contains(active) && /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName);
}

/**
 * Pointer drag that works the same for mouse, pen and touch.
 * handlers: { start(event) -> context | false, move(event, context, delta), end(event, context, moved) }
 * While a drag is in progress `pointer.dragging` is true; renderers check it so they never
 * replace the element that holds the pointer capture.
 */
export const pointer = { dragging: false };

export function drag(el, handlers) {
  el.addEventListener('pointerdown', (down) => {
    if (down.button > 0) return;
    const context = handlers.start ? handlers.start(down) : {};
    if (context === false) return;
    let moved = false;
    pointer.dragging = true;
    el.setPointerCapture(down.pointerId);
    const move = (event) => {
      const delta = { x: event.clientX - down.clientX, y: event.clientY - down.clientY };
      if (!moved && Math.hypot(delta.x, delta.y) < 4) return;
      moved = true;
      handlers.move?.(event, context, delta);
    };
    const end = (event) => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', end);
      el.removeEventListener('pointercancel', end);
      pointer.dragging = false;
      handlers.end?.(event, context, moved);
      // Renders that were held back while the pointer was down can run now.
      window.dispatchEvent(new CustomEvent('gesture-end'));
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', end);
    el.addEventListener('pointercancel', end);
  });
}
