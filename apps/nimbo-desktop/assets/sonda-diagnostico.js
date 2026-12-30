// Nimbo diagnostic probe. Injected only with NIMBO_DIAGNOSTICO=1 (src/engine.rs), never in
// normal use. Counts which page code keeps scheduling work or reading layout, so that a
// page that keeps a core busy while idle can be traced to the call that loops. Every three
// seconds it writes the busiest call sites to the console, which the diagnostic log keeps.
(() => {
  if (window.__nimboSonda) return;
  window.__nimboSonda = true;
  const counts = new Map();
  const every = window.setInterval.bind(window);
  const where = () => {
    const frames = String(new Error().stack || '').split('\n').filter(Boolean);
    return frames.slice(2, 4).map((f) => f.replace(/\?[^:]*/, '')).join(' < ').slice(0, 220);
  };
  const hit = (kind) => {
    const key = kind + ' @ ' + where();
    counts.set(key, (counts.get(key) || 0) + 1);
  };
  const wrap = (target, name, kind) => {
    const original = target && target[name];
    if (typeof original !== 'function') return;
    target[name] = function (...args) { hit(kind); return original.apply(this, args); };
  };
  const wrapGetter = (proto, name) => {
    const d = proto && Object.getOwnPropertyDescriptor(proto, name);
    if (!d || !d.get) return;
    Object.defineProperty(proto, name, { ...d, get() { hit(name); return d.get.call(this); } });
  };
  const wrapCallback = (name) => {
    const Original = window[name];
    if (typeof Original !== 'function') return;
    window[name] = function (callback, ...rest) {
      return new Original(function (...a) { hit(name + ' callback'); return callback.apply(this, a); }, ...rest);
    };
    window[name].prototype = Original.prototype;
  };
  wrap(window, 'setTimeout', 'setTimeout');
  wrap(window, 'setInterval', 'setInterval');
  wrap(window, 'requestAnimationFrame', 'requestAnimationFrame');
  wrap(window, 'queueMicrotask', 'queueMicrotask');
  wrap(window, 'postMessage', 'window.postMessage');
  wrap(window, 'getComputedStyle', 'getComputedStyle');
  wrap(window, 'matchMedia', 'matchMedia');
  wrap(window.MessagePort && MessagePort.prototype, 'postMessage', 'MessagePort.postMessage');
  wrap(Element.prototype, 'getBoundingClientRect', 'getBoundingClientRect');
  wrap(Element.prototype, 'getClientRects', 'getClientRects');
  wrap(Element.prototype, 'scrollIntoView', 'scrollIntoView');
  wrap(window.Promise && Promise.prototype, 'then', 'Promise.then');
  wrap(window.EventTarget && EventTarget.prototype, 'dispatchEvent', 'dispatchEvent');
  for (const name of ['offsetWidth', 'offsetHeight', 'offsetTop', 'offsetLeft', 'offsetParent']) wrapGetter(HTMLElement.prototype, name);
  for (const name of ['clientWidth', 'clientHeight', 'scrollTop', 'scrollLeft', 'scrollWidth', 'scrollHeight']) wrapGetter(Element.prototype, name);
  for (const name of ['MutationObserver', 'ResizeObserver', 'IntersectionObserver']) wrapCallback(name);
  const missing = ['requestIdleCallback', 'scheduler', 'Notification', 'cookieStore'].filter((n) => !(n in window))
    .concat('checkVisibility' in Element.prototype ? [] : ['Element.checkVisibility']);
  console.log('nimbo-sonda ausentes: ' + missing.join(', '));
  const start = Date.now();
  const report = () => {
    const top = [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
    counts.clear();
    for (const [key, n] of top) console.log('nimbo-sonda ' + Math.round((Date.now() - start) / 1000) + 's ' + n + 'x ' + key);
  };
  every(report, 3000);
})();
