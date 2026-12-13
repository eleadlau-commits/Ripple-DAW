// Every page a browser opens runs with the song's copy as a read-only mirror of Rust's
// (app/web/lite/songstore.js strict): an edit that is not a Rust command throws where it is made.
// RIPPLE_SONG_STRICT=0 leaves the browser as it is.
module.exports = function strictSong(browser) {
  if (process.env.RIPPLE_SONG_STRICT === '0') return browser;
  const newContext = browser.newContext.bind(browser);
  browser.newContext = async (...a) => {
    const c = await newContext(...a);
    await c.addInitScript(() => { globalThis.RIPPLE_SONG_STRICT = true; });
    return c;
  };
  return browser;
};
