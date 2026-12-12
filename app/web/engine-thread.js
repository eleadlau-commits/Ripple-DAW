// One of the engine's worker threads in the browser (M23): the page starts it when the engine
// asks (engine-worklet.js posts 'spawn', lite/threads.js answers), with the threads build's
// module, its shared memory, the thread's id and its start argument.
import { startThread } from './lite/wasi-threads.js';

self.onmessage = (e) => {
  startThread(e.data);
  self.close();
};
