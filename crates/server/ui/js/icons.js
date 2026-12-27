// One icon set: 24px grid, 1.75 stroke, round joins. Icons are decorative; the control
// that holds one carries the label.

import { s } from './dom.js';

const PATHS = {
  library: 'M4 4h7v7H4z M13 4h7v7h-7z M4 13h7v7H4z M13 13h7v7h-7z',
  generate: 'M12 3v4 M12 17v4 M3 12h4 M17 12h4 M6 6l2.5 2.5 M15.5 15.5L18 18 M6 18l2.5-2.5 M15.5 8.5L18 6',
  components: 'M4 8l8-4 8 4-8 4z M4 8v8l8 4 8-4V8 M12 12v8',
  appearance: 'M12 3c4 4.5 6 7.3 6 10a6 6 0 0 1-12 0c0-2.7 2-5.5 6-10z',
  pose: 'M12 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4z M6 10l6 1 6-1 M12 11v5 M12 16l-3 5 M12 16l3 5',
  relations: 'M9 15l6-6 M10.5 6.5l1-1a4 4 0 0 1 5.7 5.7l-1 1 M13.5 17.5l-1 1a4 4 0 0 1-5.7-5.7l1-1',
  files: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
  metadata: 'M3 12V4h8l10 10-8 8z M7.5 7.5h.01',
  validate: 'M12 3l8 3v6c0 4.5-3.2 8-8 9-4.8-1-8-4.5-8-9V6z M9 12l2 2 4-4',
  stage: 'M4 20V5 M4 5h11l-2 4 2 4H4',
  undo: 'M9 6L4 11l5 5 M4 11h9a5 5 0 0 1 0 10h-2',
  redo: 'M15 6l5 5-5 5 M20 11h-9a5 5 0 0 0 0 10h2',
  dice: 'M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M8 8h.01 M16 8h.01 M12 12h.01 M8 16h.01 M16 16h.01',
  compare: 'M12 3v18 M4 5h5v14H4z M15 5h5v14h-5z',
  save: 'M5 3h11l5 5v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M7 3v6h8V3 M7 21v-7h10v7',
  export: 'M12 15V3 M7 8l5-5 5 5 M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4',
  import: 'M12 3v12 M7 10l5 5 5-5 M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4',
  lock: 'M6 11h12v9H6z M8 11V8a4 4 0 0 1 8 0v3',
  unlock: 'M6 11h12v9H6z M8 11V8a4 4 0 0 1 7.5-2',
  check: 'M5 12l5 5 9-10',
  x: 'M6 6l12 12 M18 6L6 18',
  plus: 'M12 5v14 M5 12h14',
  minus: 'M5 12h14',
  trash: 'M4 7h16 M9 7V4h6v3 M6 7l1 13h10l1-13',
  warn: 'M12 4l9 16H3z M12 10v4 M12 17h.01',
  error: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z M9 9l6 6 M15 9l-6 6',
  info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z M12 11v5 M12 8h.01',
  play: 'M7 4l13 8-13 8z',
  pause: 'M7 4h3v16H7z M14 4h3v16h-3z',
  stop: 'M6 6h12v12H6z',
  restart: 'M4 4v6h6 M4 10a8 8 0 1 1 2 6',
  step: 'M6 4l10 8-10 8z M18 4v16',
  loop: 'M17 3l3 3-3 3 M4 11V9a3 3 0 0 1 3-3h13 M7 21l-3-3 3-3 M20 13v2a3 3 0 0 1-3 3H4',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14z M20 20l-4-4',
  fit: 'M4 9V4h5 M20 9V4h-5 M4 15v5h5 M20 15v5h-5',
  orbit: 'M4 12c0-2.2 3.6-4 8-4s8 1.8 8 4-3.6 4-8 4c-1.4 0-2.700-.2-3.800-.5 M9 13l-1.800 2.500 2.800 1.300 M12 3v5 M12 16v5',
  copy: 'M8 8h12v12H8z M4 16V4h12',
  up: 'M12 19V5 M6 11l6-6 6 6',
  down: 'M12 5v14 M6 13l6 6 6-6',
  image: 'M4 5h16v14H4z M4 16l5-5 4 4 3-3 4 4 M9 9h.01',
  history: 'M12 7v5l3 2 M4 12a8 8 0 1 0 3-6.2L4 8 M4 4v4h4',
  grip: 'M9 6h.01 M15 6h.01 M9 12h.01 M15 12h.01 M9 18h.01 M15 18h.01',
  move: 'M4 18c4-10 10-10 16-12 M15 5l5 1-2 5',
  jump: 'M3 19c3-14 15-14 18 0 M17 16l4 3 M21 14v5',
  wait: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z M12 8v4l3 2',
  turn: 'M4 12a8 8 0 1 1 8 8 M4 12L2 9 M4 12l3-2',
  play_animation: 'M4 5h16v14H4z M8 5v14 M16 5v14 M4 10h4 M4 14h4 M16 10h4 M16 14h4',
  interact: 'M8 13V5.5a1.5 1.5 0 0 1 3 0V11 M11 11V9.5a1.5 1.5 0 0 1 3 0V11 M14 11.5v-1a1.5 1.5 0 0 1 3 0V15a6 6 0 0 1-6 6h-1a5 5 0 0 1-4.2-2.3L3.5 15a1.5 1.5 0 0 1 2.5-1.6l2 2.1',
  globe: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z M3 12h18 M12 3c3 3 3 15 0 18 M12 3c-3 3-3 15 0 18',
  eye: 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
  anchor: 'M12 6a2 2 0 1 0 0-4 2 2 0 0 0 0 4z M12 6v15 M5 13a7 7 0 0 0 14 0 M8 10h8',
};

export function icon(name, size = 20) {
  const paths = (PATHS[name] || PATHS.info).split(' M').map((d, i) => (i ? `M${d}` : d));
  return s('svg', { class: 'icon', viewBox: '0 0 24 24', width: size, height: size, fill: 'none', stroke: 'currentColor', 'stroke-width': '1.75', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true', focusable: 'false' },
    paths.map((d) => s('path', { d })));
}
