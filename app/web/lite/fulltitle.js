// Titles on truncated labels: a label cut short with "…" (text-overflow: ellipsis) shows its
// whole text on hover, anywhere in the app (a pad's "Hat Clo…", a mixer strip's "Compres…").
// A label that has a title of its own keeps it.

// Whether a label `w` px of text wide is cut short in a box `box` px wide.
export const truncated = (w, box) => w > box + 1;

export function installFullTitles(doc = document) {
  doc.addEventListener('mouseover', (e) => {
    const el = e.target;
    if (!el || el.nodeType !== 1) return;
    const own = el.title && el.dataset.autoTitle == null;
    if (own) return;
    const cut = truncated(el.scrollWidth, el.clientWidth) && doc.defaultView.getComputedStyle(el).textOverflow === 'ellipsis';
    if (cut) {
      el.title = el.textContent.trim();
      el.dataset.autoTitle = '';
    } else if (el.dataset.autoTitle != null) {
      el.removeAttribute('title');
      delete el.dataset.autoTitle;
    }
  }, { passive: true });
}
