// A device panel that fits (M26): the rules splitter.js and rollbar.js follow, kept apart so
// they can be tested without a page.
//
// - The panel's default height comes from the selected track's tallest device: the panel grows
//   to show it whole (never below the plain default, never past the splitter's clamp). A height
//   the user dragged to always wins.
// - A device that appears in the chain shown (added from "+" or the browser, a pad's sampler
//   opened) is scrolled into view.

// The height the panel needs to show a device `tallest` px tall whole, with `chrome` px of its
// own (padding, border, a scroll bar): at least `floor`, rounded up.
export function fitHeight(tallest, chrome, floor) {
  const t = Number(tallest) || 0;
  if (t <= 0) return floor;
  return Math.max(floor, Math.ceil(t + (Number(chrome) || 0)));
}

// How far to scroll a view that shows [view0, view1) so that [el0, el1) is inside it, `pad` px
// from its edges: 0 when it already is. Something larger than the view shows its start.
export function scrollToShow(view0, view1, el0, el1, pad = 8) {
  const room = view1 - view0;
  if (el1 - el0 + 2 * pad > room) return el0 - pad - view0;
  if (el0 - pad < view0) return el0 - pad - view0;
  if (el1 + pad > view1) return el1 + pad - view1;
  return 0;
}

// The devices `after` has that `before` hadn't, in `after`'s order. Both are lists of keys.
export function added(before, after) {
  const was = new Set(before);
  return after.filter((k) => !was.has(k));
}
