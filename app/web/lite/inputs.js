// The audio interface's inputs a track records from (gaps-found 7): named after the interface
// ("Focusrite In 1", "Focusrite In 1+2") by the desktop app (ripple-native recording.rs,
// status.audio.inputs), or "In 1", "In 2", "In 1+2" for the browser's input. Shown on the
// track header and in the mixer's Audio From, and what the engine is told to record.
import * as L from '../../../core/lite.js';

// { channels, list: [{ channel, stereo, name }] }: the desktop app's, or the browser input's
// (its channels once opened; two until then).
export function interfaceInputs(engine) {
  const a = engine?.status?.audio?.inputs;
  if (a && Array.isArray(a.list)) return { channels: a.channels | 0, list: a.list, device: a.device || '' };
  const n = engine?.native ? 2 : Math.max(1, engine?.input?.channels || 2);
  const list = [];
  for (let c = 0; c < n; c++) list.push({ channel: c, stereo: false, name: `In ${c + 1}` });
  for (let c = 0; c + 1 < n; c += 2) list.push({ channel: c, stereo: true, name: `In ${c + 1}+${c + 2}` });
  return { channels: n, list, device: '' };
}

// A menu value for an interface input, and back ({ channel, stereo } or null).
export const inputKey = (i) => `in:${i.channel}${i.stereo ? ':2' : ''}`;
export function parseInputKey(v) {
  const m = /^in:(\d+)(:2)?$/.exec(String(v));
  return m ? { channel: Number(m[1]), stereo: !!m[2] } : null;
}

// The name of a track's interface input; one the interface hasn't got says so.
export function interfaceInputName(input, ins) {
  const i = L.interfaceInput(input);
  const hit = ins.list.find((x) => x.channel === i.channel && x.stereo === i.stereo);
  if (hit) return hit.name;
  const n = i.stereo ? `In ${i.channel + 1}+${i.channel + 2}` : `In ${i.channel + 1}`;
  return ins.channels === 0 ? 'No inputs open' : `${n} (not on the interface)`;
}

// Whether a track's interface input is there to record from.
export function inputPresent(input, ins) {
  const i = L.interfaceInput(input);
  return ins.channels > i.channel + (i.stereo ? 1 : 0);
}

// What an audio track records and monitors, in a few words for its header: the interface's
// input by name, or its Audio From (another track, a return, the master, Link Audio).
export function recordSourceName(t, tracks, engine, returns = []) {
  const from = t.input?.from;
  if (from == null) return interfaceInputName(t.input, interfaceInputs(engine));
  if (from === 'master') return 'Resampling';
  if (from === 'link') return 'Link Audio';
  const r = returns.find((x) => x.lane === from);
  if (r) return `${r.key} ${r.name}`;
  const src = tracks.find((x) => x.lane === from);
  return src ? `${src.lane + 1} ${src.name}` : 'Another track';
}

// The interface inputs as [value, name] menu choices.
export const inputChoices = (ins) => ins.list.map((i) => [inputKey(i), i.name]);
