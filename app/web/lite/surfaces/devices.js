// Device control from a controller's knobs, as Push's device banks: eight parameters of the
// selected device a bank (the device last clicked in the device panel, or else the first on the
// selected track), stepped with the surface's bank buttons, and each knob's value sent back to
// its LED ring where the controller has them (only values that changed).

export const BANK = 8;

// The bank `bank` of a device's parameters (eight, or fewer in the last), and how many banks.
export function bankOf(params, bank) {
  const banks = Math.max(1, Math.ceil(params.length / BANK));
  const b = Math.max(0, Math.min(banks - 1, bank));
  return { bank: b, banks, params: params.slice(b * BANK, b * BANK + BANK) };
}

// A knob's new position (0..1) from its message value (0..127): absolute, relative in two's
// complement (1 up, 127 down), or relative around 64 (65 up, 63 down).
export function knobPosition(mode, raw, cur) {
  if (mode === 'absolute') return raw / 127;
  const d = mode === 'relative-offset' ? raw - 64 : raw < 64 ? raw : raw - 128;
  return Math.max(0, Math.min(1, (cur ?? 0) + d / 127));
}

// surface: an 'encoders' surface (index.js); device() → { lane, id, name, params: [{ name,
// target }] } or null; control: { get(target), set(target, pos, last), settle(), text(target,
// pos) } (midimap.js); send(device, bytes); toast(text).
export function createDeviceControl({ device, control, send = () => {}, toast = () => {} }) {
  const st = { bank: 0, devId: null, seen: new Map() }; // seen: device name → surface
  const shown = new Map(); // `${name}:${cc}` → value sent
  let settleTimer = 0;

  function current() {
    const d = device();
    if (!d) return null;
    if (d.id !== st.devId) { st.devId = d.id; st.bank = 0; }
    return { d, ...bankOf(d.params, st.bank) };
  }

  const hears = (spec, m) => spec && spec.type === m.type && spec.number === m.number && (m.channel == null || m.channel < 0 || spec.channel === m.channel);

  // One message from `surface` on its device: true if it was the surface's.
  function handle(surface, m) {
    const enc = surface.encoders;
    st.seen.set(m.device, surface);
    if (hears(surface.bank?.prev, m) || hears(surface.bank?.next, m)) {
      if (m.value > 0) step(hears(surface.bank.next, m) ? 1 : -1);
      return true;
    }
    if (m.type !== 'cc' || (m.channel != null && m.channel >= 0 && m.channel !== enc.channel)) return false;
    const i = enc.ccs.indexOf(m.number);
    if (i < 0) return false;
    const c = current();
    const p = c?.params[i];
    if (!p) return true;
    const raw = Math.round(m.value * 127);
    const pos = knobPosition(enc.mode, raw, control.get(p.target));
    control.set(p.target, pos, true);
    // The ring already shows what the knob sent: no echo.
    shown.set(`${m.device}:${enc.ccs[i]}`, Math.round(pos * 127));
    clearTimeout(settleTimer);
    settleTimer = setTimeout(() => control.settle?.(), 500);
    return true;
  }

  function step(dir) {
    const c = current();
    if (!c) { toast('Select a device to control it from the knobs'); return; }
    const b = bankOf(c.d.params, st.bank + dir);
    st.bank = b.bank;
    const first = b.params[0], last = b.params[b.params.length - 1];
    toast(`${c.d.name}: ${first ? first.name : '—'}${last && last !== first ? ` to ${last.name}` : ''} (bank ${b.bank + 1} of ${b.banks})`);
    refresh();
  }

  // Sends the values that changed to the rings of the surfaces heard so far.
  function refresh() {
    const c = current();
    for (const [name, surface] of st.seen) {
      const enc = surface.encoders;
      if (!enc.feedback) continue;
      enc.ccs.forEach((cc, i) => {
        const p = c?.params[i];
        const pos = p ? control.get(p.target) : 0;
        const v = Math.max(0, Math.min(127, Math.round((pos ?? 0) * 127)));
        const k = `${name}:${cc}`;
        if (shown.get(k) === v) return;
        shown.set(k, v);
        send(name, [0xb0 | enc.channel, cc, v]);
      });
    }
  }

  return { state: st, handle, refresh, step, current };
}
