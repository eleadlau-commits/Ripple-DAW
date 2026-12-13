// Sync, as Live's: following MIDI clock (any input; midiclock.js keeps the phase), sending it
// (the desktop app, to every MIDI output, with a sync delay), and Ableton Link (the desktop app;
// engine/crates/ripple-native/src/link.rs keeps the beat in phase at the quantum; with Link
// Arrangement Sync on, as Live 13's, a start or jump in one app plays the others from the same
// bar: the desktop app tells the session ours and sends `locate` for theirs). Start Stop Sync
// off is Live 13's Tempo Only mode (starts and stops neither sent nor followed); Follow Only, as
// Live 13's, follows the session and never changes it: the tempo field, Play and Record are
// held while it is on, and the song's tempo is kept at the session's. Loading a song while in
// a session with others takes the session's tempo rather than sending the song's (Link's test
// plan, TEMPO-3). Not saved
// with the song: the delay and the quantum are this computer's settings (localStorage), set in
// the Audio box.
//
// Outside tempos go through the song's live path (song.js followTempo): following never adds
// undo steps, and when it is switched off one step goes back to the tempo the song had (or
// none if it didn't move). While recording, the tempo is held, not refused, and following
// carries on: a tempo change under an audio take would move the beats against what was played,
// so the take keeps the tempo it began with, the phase lock holds the beat on the clock's
// meanwhile (the engine defers its nudges while it records, so takes are never split; at most
// a few milliseconds build up over a long take), and the held tempo lands when recording stops.
//
// Link Audio (the desktop app; link.rs `audio`): our master sent as a named channel to the
// Ripples in the session that ask for it, and one of theirs played as two more inputs, which a
// track records or monitors with Audio From "Link Audio". The Tempo Follower (the desktop app;
// tempo_follow.rs) listens to an input and moves the song's tempo, as Link's tempo does.

import { createClockIn } from './midiclock.js';
import { RATE } from './engine.js';
import * as L from '../../../core/lite.js';

export const SYNC_KEY = 'ripple.sync';
export const QUANTA = [1, 2, 4, 8];

// The saved settings: { clockDelay (ms, -500..500), quantum (1, 2, 4 or 8 beats), arrange
// (Link Arrangement Sync; off unless set), startStop (Link Start Stop Sync; on unless set),
// followOnly (Link Follow Only; off unless set), audioName (Link Audio's channel name), followChannel
// (the Tempo Follower's input, 0 for input 1) }.
export const AUDIO_NAME = 'Ripple Workspace';
export const FOLLOW_INPUTS = 8;

export function syncSettings(text) {
  let v = {};
  try { v = JSON.parse(text || '{}') || {}; } catch { v = {}; }
  const d = Number(v.clockDelay);
  return {
    clockDelay: Number.isFinite(d) ? Math.max(-500, Math.min(500, Math.round(d * 10) / 10)) : 0,
    quantum: QUANTA.includes(Number(v.quantum)) ? Number(v.quantum) : 4,
    arrange: v.arrange === true,
    startStop: v.startStop !== false,
    followOnly: v.followOnly === true,
    audioName: typeof v.audioName === 'string' && v.audioName.trim() ? v.audioName.trim().slice(0, 40) : AUDIO_NAME,
    followChannel: Number.isInteger(v.followChannel) ? Math.max(0, Math.min(FOLLOW_INPUTS - 1, v.followChannel)) : 0,
  };
}

// The label on Arrangement Sync: it is Ripple's own entry in Link's session.
export const ARRANGE_NOTE = 'Arrangement Sync works between copies of Ripple Workspace (Live 13’s format isn’t published).';
// Link Audio likewise: Ripple's own format.
// Follow Only, as Live 13's.
export const FOLLOW_NOTE = 'Follow Only: this app follows the Link session’s tempo, and its starts and stops as the boxes above say, but never changes them; its tempo, Play and Record wait while it is on.';
export const AUDIO_NOTE = 'Link Audio works between copies of Ripple Workspace: it sends the master as a channel, and plays one of theirs as the Audio From “Link Audio”.';

// The Link Audio channels on offer (status.sync.link.audio.channels) as select choices:
// [[id, label]], none first; a channel in another Link session is marked (its timing differs).
export function audioChoices(channels = []) {
  return [['', 'None'], ...channels.map((c) => [c.id, c.inSession ? c.name : `${c.name} (other session)`])];
}

// Where Link Arrangement Sync puts the playhead: the arrangement's beat (quarter notes from bar
// one) as seconds on the song's time scale, through its tempo map.
export function locateTime(tempo, beat) {
  return Math.max(0, L.timeAt(L.tempoMap(tempo), beat));
}

// engine, song, ui ({ playing }), playStop(), seek(seconds), toast(text), connect() (opens MIDI
// inputs), storage (localStorage).
export function createSync({ engine, song, ui, playStop, seek, toast = () => {}, connect = async () => {}, storage = globalThis.localStorage }) {
  const st = { clockIn: false, clockOut: false, link: false, sentBpm: null, sessionBpm: null, room: null, audioSend: false, audioFrom: '', follow: false, ...syncSettings(storage?.getItem?.(SYNC_KEY)) };

  function follow(bpm, label) {
    if (song.followTempo(bpm, label)) st.sentBpm = song.tempo().bpm;
  }

  // The engine's beat heard at `t` (seconds on performance.now's clock): the browser's (the
  // desktop app's messages bring their own).
  function beatAt(t) {
    if (!ui.playing || !song.room) return null;
    const ctx = engine.ctx;
    const late = (ctx?.outputLatency || 0) + (ctx?.baseLatency || 0);
    const ago = performance.now() / 1000 - t;
    const sec = engine.position() / RATE - ago - late;
    return L.beatAt(L.tempoMapOf(song.room), Math.max(0, sec));
  }

  const clockIn = createClockIn({
    tempo: (bpm) => follow(bpm, 'Tempo (MIDI clock)'),
    start: () => { seek(0); if (!ui.playing) playStop(); },
    continue: () => { if (!ui.playing) playStop(); },
    stop: () => { if (ui.playing) playStop(); },
    position: (beat) => { if (!ui.playing) seek(L.timeAt(L.tempoMapOf(song.room), beat)); },
    nudge: (frames) => engine.nudgePhase?.(frames),
    beatAt,
  }, { rate: RATE });

  function send() {
    engine.sync?.({
      clockOut: st.clockOut ? engine.status.sync?.outputs || [] : [],
      link: st.link,
      clockDelay: st.clockDelay,
      quantum: st.quantum,
      arrange: st.arrange,
      // Arrangement Sync shares starts and stops too (Live 13's Arrangement mode).
      startStop: st.startStop || st.arrange,
      followOnly: st.followOnly,
      linkAudio: { send: st.audioSend, name: st.audioName, from: st.audioFrom },
    });
    globalThis.document?.getElementById('link-btn')?.classList.toggle('on', st.link);
  }

  function save() {
    try { storage?.setItem?.(SYNC_KEY, JSON.stringify({ clockDelay: st.clockDelay, quantum: st.quantum, arrange: st.arrange, startStop: st.startStop, followOnly: st.followOnly, audioName: st.audioName, followChannel: st.followChannel })); } catch { /* private mode */ }
  }

  // Start Stop Sync shows ticked (and fixed) while Arrangement Sync is on, which includes it.
  function showModes() {
    const box = globalThis.document?.getElementById('link-startstop');
    if (!box) return;
    box.checked = st.startStop || st.arrange;
    box.disabled = st.arrange;
  }

  function sendFollow() {
    engine.tempoFollow?.(st.follow ? st.followChannel : null);
  }

  // The Link Audio and Tempo Follower rows, kept up to date with the desktop app's status.
  let shown = '', frames = 0;
  function refresh() {
    const doc = globalThis.document;
    const pick = doc?.getElementById('link-audio-from');
    if (!pick) return;
    const link = engine.status?.sync?.link;
    const channels = link?.audio?.channels || [];
    const key = JSON.stringify([channels, st.audioFrom]);
    if (key !== shown) {
      shown = key;
      const choices = audioChoices(channels);
      // The chosen one stays listed while it is quiet, so the choice isn't lost.
      if (st.audioFrom && !choices.some(([id]) => id === st.audioFrom)) choices.push([st.audioFrom, 'Gone quiet']);
      pick.replaceChildren(...choices.map(([id, label]) => {
        const o = doc.createElement('option');
        o.value = id;
        o.textContent = label;
        return o;
      }));
      pick.value = st.audioFrom;
    }
    const a = link?.audio;
    const info = doc.getElementById('link-audio-info');
    if (info) {
      const parts = [];
      if (st.audioSend) parts.push(`${a?.listeners || 0} listening`);
      if (st.audioFrom && a?.lateMs != null) parts.push(`playing ${Math.round(a.lateMs)} ms behind${a.lost ? `, ${a.lost} lost` : ''}`);
      const t = !st.link && (st.audioSend || st.audioFrom) ? 'Turn Link on to use Link Audio' : parts.join(' · ');
      if (info.textContent !== t) info.textContent = t;
    }
    const f = engine.status?.sync?.follow;
    const fInfo = doc.getElementById('follow-info');
    const text = (el, t) => { if (el && el.textContent !== t) el.textContent = t; };
    text(fInfo, st.follow ? (f?.bpm ? `Hearing ${f.bpm.toFixed(2)} bpm` : 'Listening…') : '');
  }

  // The Sync rows of the Audio box (made here, so the page's markup stays as it is).
  function mountSettings(box) {
    if (!box || box.querySelector('.sync-settings')) return;
    const wrap = document.createElement('div');
    wrap.className = 'sync-settings';
    wrap.innerHTML = `<h3>Sync</h3>
      <label>MIDI clock out sync delay <input id="sync-delay" type="number" min="-500" max="500" step="0.5"> ms</label>
      <label>Link quantum <select id="link-quantum">${QUANTA.map((q) => `<option value="${q}">${q} beat${q === 1 ? '' : 's'}</option>`).join('')}</select></label>
      <label><input id="link-startstop" type="checkbox"> Link Start Stop Sync</label>
      <label><input id="link-arrange" type="checkbox"> Link Arrangement Sync</label>
      <label><input id="link-follow-only" type="checkbox"> Link Follow Only</label>
      <p class="hint" id="link-follow-note">${FOLLOW_NOTE}</p>
      <p class="hint" id="link-arrange-note">${ARRANGE_NOTE}</p>
      <label><input id="link-audio-send" type="checkbox"> Link Audio: send the master as <input id="link-audio-name" type="text" maxlength="40" size="16"></label>
      <label>Link Audio in <select id="link-audio-from"></select> <small id="link-audio-info"></small></label>
      <p class="hint">${AUDIO_NOTE}</p>
      <label><input id="follow-on" type="checkbox"> Tempo Follower, listening to input <select id="follow-channel">${Array.from({ length: FOLLOW_INPUTS }, (_, i) => `<option value="${i}">${i + 1}</option>`).join('')}</select> <small id="follow-info"></small></label>
      <p class="hint">Sync delay moves the clock sent to your MIDI gear later (positive) or earlier (negative), to line it up with what you hear. Link lines up the beat with the other apps' at the quantum; Arrangement Sync also plays every Ripple in the session from the same bar when one starts or jumps. The Tempo Follower moves the song's tempo to the beat it hears on that input (a drummer, a band).</p>`;
    const row = box.querySelector('.row');
    box.insertBefore(wrap, row);
    const delay = wrap.querySelector('#sync-delay'), quantum = wrap.querySelector('#link-quantum'), arrange = wrap.querySelector('#link-arrange');
    delay.value = st.clockDelay;
    quantum.value = String(st.quantum);
    arrange.checked = st.arrange;
    arrange.onchange = () => api.setArrange(arrange.checked);
    const startStop = wrap.querySelector('#link-startstop'), followOnly = wrap.querySelector('#link-follow-only');
    startStop.onchange = () => api.setStartStop(startStop.checked);
    followOnly.checked = st.followOnly;
    followOnly.onchange = () => api.setFollowOnly(followOnly.checked);
    showModes();
    delay.onchange = () => { st.clockDelay = syncSettings(JSON.stringify({ clockDelay: delay.value })).clockDelay; delay.value = st.clockDelay; save(); send(); };
    quantum.onchange = () => { st.quantum = syncSettings(JSON.stringify({ quantum: quantum.value })).quantum; save(); send(); };
    const aSend = wrap.querySelector('#link-audio-send'), aName = wrap.querySelector('#link-audio-name'), aFrom = wrap.querySelector('#link-audio-from');
    aSend.checked = st.audioSend;
    aName.value = st.audioName;
    aSend.onchange = () => api.setAudioSend(aSend.checked);
    aName.onchange = () => { api.setAudioName(aName.value); aName.value = st.audioName; };
    aFrom.onchange = () => api.setAudioFrom(aFrom.value);
    const fOn = wrap.querySelector('#follow-on'), fCh = wrap.querySelector('#follow-channel');
    fOn.checked = st.follow;
    fCh.value = String(st.followChannel);
    fOn.onchange = () => api.setFollow(fOn.checked);
    fCh.onchange = () => api.setFollowChannel(Number(fCh.value));
    refresh();
  }

  const api = {
    state: st,
    clock: clockIn,
    send,
    mountSettings,
    // One MIDI clock message (t seconds; `beat` the engine's heard beat at t when the desktop
    // app sent it).
    feed(data, t, beat) { if (st.clockIn) clockIn.feed(data, t, beat); },
    // Link's news: the session's tempo and transport, and (Arrangement Sync) where the
    // arrangement plays from, which comes before a start it goes with.
    link(m) {
      if (!st.link) return;
      if (m.bpm) { st.sessionBpm = Math.round(m.bpm * 1000) / 1000; follow(m.bpm, 'Tempo (Link)'); }
      if (m.locate != null && st.arrange && song.room) seek(locateTime(song.tempo(), m.locate));
      if (m.playing != null && m.playing !== ui.playing) playStop();
    },
    async setClockIn(on) {
      st.clockIn = on;
      if (on) await connect();
      else if (!st.link && !st.follow) song.endFollow();
    },
    setClockOut(on) { st.clockOut = on; send(); },
    setLink(on) {
      st.link = on;
      st.room = song.room?.id;
      if (on) { st.sentBpm = st.sessionBpm = song.tempo().bpm; engine.linkTempo?.(st.sentBpm); }
      else if (!st.clockIn && !st.follow) song.endFollow();
      send();
    },
    setClockDelay(ms) { st.clockDelay = syncSettings(JSON.stringify({ clockDelay: ms })).clockDelay; save(); send(); },
    setQuantum(q) { st.quantum = syncSettings(JSON.stringify({ quantum: q })).quantum; save(); send(); },
    // Link Audio: our master out (as the channel name), and one of theirs in ('' none).
    setAudioSend(on) { st.audioSend = !!on; send(); refresh(); },
    setAudioName(name) { st.audioName = syncSettings(JSON.stringify({ audioName: name })).audioName; save(); send(); },
    setAudioFrom(id) { st.audioFrom = typeof id === 'string' ? id : ''; send(); refresh(); },
    // The input channel Link Audio plays on (for a track's Audio From "Link Audio").
    audioChannel() { return engine.status?.sync?.link?.audio?.channel ?? 2; },
    // The Tempo Follower: on or off, and the input it listens to.
    setFollow(on) {
      st.follow = !!on;
      if (!st.follow && !st.link && !st.clockIn) song.endFollow();
      sendFollow();
      refresh();
    },
    setFollowChannel(c) { st.followChannel = syncSettings(JSON.stringify({ followChannel: c })).followChannel; save(); if (st.follow) sendFollow(); },
    // The Tempo Follower's news: the tempo it hears.
    tempoFollow(m) { if (st.follow && m.bpm) follow(m.bpm, 'Tempo (Follower)'); },
    setArrange(on) {
      st.arrange = !!on;
      const box = globalThis.document?.getElementById('link-arrange');
      if (box) box.checked = st.arrange;
      showModes();
      save();
      send();
    },
    // Link Start Stop Sync (off: Tempo Only).
    setStartStop(on) { st.startStop = !!on; showModes(); save(); send(); },
    // Link Follow Only: the session leads; the desktop app brings us to it.
    setFollowOnly(on) {
      st.followOnly = !!on;
      const box = globalThis.document?.getElementById('link-follow-only');
      if (box) box.checked = st.followOnly;
      save();
      send();
    },
    // Whether the session leads this app now (Link on with Follow Only): its tempo, Play and
    // Record wait.
    following() { return st.link && st.followOnly; },
    // Every frame: the song's tempo to Link, and a tempo held through a recording once it ends.
    frame() {
      if (song.followHeld) song.releaseFollow();
      if (st.link && song.room) {
        const t = song.tempo();
        const session = st.sessionBpm;
        // A song opened while others are in the session takes its tempo (TEMPO-3); with
        // Follow Only the song keeps the session's tempo whatever is edited.
        const opened = song.room.id !== st.room && (engine.status?.sync?.link?.peers || 0) > 0;
        st.room = song.room.id;
        if ((opened || st.followOnly) && session > 0) {
          if (t.bpm !== session || t.points?.length) {
            if (song.followTempo(session, 'Tempo (Link)')) st.sentBpm = song.tempo().bpm;
            else st.room = null; // held while recording: again later
          }
        } else if (t.bpm !== st.sentBpm) { st.sentBpm = st.sessionBpm = t.bpm; engine.linkTempo?.(st.sentBpm); }
      }
      const bpm = globalThis.document?.getElementById('bpm');
      if (bpm && bpm.disabled !== api.following()) {
        bpm.disabled = api.following();
        bpm.title = bpm.disabled ? 'Link Follow Only: the session sets the tempo' : 'Tempo (beats per minute)';
      }
      if (++frames % 15 === 0) refresh();
    },
  };
  return api;
}
