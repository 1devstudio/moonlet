// Trackpad gestures over a page (X121). The moonlet-design:// scheme puts
// this script in every page it serves, after the zoom script. The page is on
// a host of its own, so its wheel events never reach the app. On the canvas
// the page is a picture that takes clicks only to pick elements: this takes
// every wheel event from it and passes it on, and the canvas moves or zooms
// (src/lib/designGestures.ts gestureFrom). In Play, once the app says so, the
// page scrolls itself and only a pinch or ⌘ + scroll is passed on. WebKit
// sends a pinch as a wheel event with ctrlKey. It also tells the app the
// height of the page when asked, for a frame fitted to it.
// No quote character anywhere in this file, as in design_release.js.
(() => {
  const app = window.parent;
  if (!app || app === window) return;
  const post = (m) => app.postMessage(m, `*`);
  const num = (n) => String(Math.round(n * 1000) / 1000);
  const LINE = 16;
  // Whether the page scrolls itself (Play), else the canvas does.
  let own = false;

  // The height of the page as written: its body and the body margins, never
  // the root, which is at least as tall as the frame, so a frame fitted to a
  // short page shrinks.
  const height = () => {
    const body = document.body;
    if (!body) return document.documentElement.scrollHeight;
    const css = getComputedStyle(body);
    return Math.ceil(body.scrollHeight + (parseFloat(css.marginTop) || 0) + (parseFloat(css.marginBottom) || 0));
  };

  addEventListener(`message`, (e) => {
    if (e.source !== app) return;
    if (e.data === `moonlet:gesture=page`) own = true;
    else if (e.data === `moonlet:gesture=canvas`) own = false;
    else if (e.data === `moonlet:height?`) post(`moonlet:height=${height()}`);
  });

  addEventListener(
    `wheel`,
    (e) => {
      const zoom = e.ctrlKey || e.metaKey;
      if (own && !zoom) return;
      e.preventDefault();
      const k = e.deltaMode === 1 ? LINE : 1;
      post(`moonlet:wheel=${num(e.deltaX * k)},${num(e.deltaY * k)},${num(e.clientX)},${num(e.clientY)},${zoom ? 1 : 0}`);
    },
    { capture: true, passive: false },
  );

  post(`moonlet:gesture?`);
})();
