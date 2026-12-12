// The ML worker: runs one job of ml-jobs.js off the page's thread and posts its progress and
// result. The page cancels a job by ending the worker (cancel message: between segments).
// It also analyses sounds for the browser (message type 'features': { type, id, left, right,
// rate } or { type, id, factory: a kit.js sound's key } → { type: 'features', id, rec } with similar.js analyse()'s record, or { type:
// 'error', id, message }), one after another in a worker that stays.
import { runJob } from './ml-jobs.js';
import { analyse } from './similar.js';

let stop = false;
const factorySound = async (key) => { const { SOUNDS, beat } = await import('./kit.js'); return key === 'beat' ? beat() : SOUNDS[key](); };
self.onmessage = async (e) => {
  if (e.data?.cancel) { stop = true; return; }
  if (e.data?.type === 'features') {
    const { id, left, right, rate, factory } = e.data;
    // A factory sound (kit.js) is made here too, so the page does none of it.
    try { self.postMessage({ type: 'features', id, rec: factory ? analyse(await factorySound(factory), null, 48000) : analyse(left, right, rate) }); } catch (err) { self.postMessage({ type: 'error', id, message: String(err?.message || err) }); }
    return;
  }
  try {
    const result = await runJob(e.data, (p) => self.postMessage({ type: 'progress', ...p }), () => stop);
    const transfer = [];
    if (result.notes) self.postMessage({ type: 'done', result });
    else {
      for (const v of Object.values(result)) transfer.push(v.left.buffer, v.right.buffer);
      self.postMessage({ type: 'done', result }, transfer);
    }
  } catch (err) {
    self.postMessage({ type: 'error', message: String(err?.message || err) });
  }
};
