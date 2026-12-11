// The ML worker: runs one job of ml-jobs.js off the page's thread and posts its progress and
// result. The page cancels a job by ending the worker (cancel message: between segments).
import { runJob } from './ml-jobs.js';

let stop = false;
self.onmessage = async (e) => {
  if (e.data?.cancel) { stop = true; return; }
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
