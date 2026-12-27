// Short interface sounds, synthesized on the spot: no audio files. Every sound is under
// a quarter of a second and quiet; the header toggle turns them off.

import { prefs } from './prefs.js';

let audio = null;

const NOTES = {
  pick: [[660, 0, 0.07]],
  tab: [[440, 0, 0.05]],
  roll: [[392, 0, 0.06], [523, 0.06, 0.06], [659, 0.12, 0.09]],
  save: [[523, 0, 0.08], [784, 0.08, 0.14]],
  error: [[196, 0, 0.16]],
};

export function play(name) {
  if (!prefs.sound || !NOTES[name]) return;
  try {
    audio ||= new (window.AudioContext || window.webkitAudioContext)();
    if (audio.state === 'suspended') audio.resume();
    for (const [frequency, delay, length] of NOTES[name]) {
      const start = audio.currentTime + delay;
      const oscillator = audio.createOscillator();
      const gain = audio.createGain();
      oscillator.type = 'triangle';
      oscillator.frequency.value = frequency;
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.exponentialRampToValueAtTime(0.07, start + 0.012);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + length);
      oscillator.connect(gain).connect(audio.destination);
      oscillator.start(start);
      oscillator.stop(start + length + 0.02);
    }
  } catch { /* sound is optional */ }
}
