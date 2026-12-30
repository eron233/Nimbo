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
    return frames.slice(3, 6).map((f) => f.replace(/\?[^:]*/, '')).join(' < ').slice(0, 300);
  };
  let calls = 0;
  let lastReport = Date.now();
  const start = lastReport;
  const hit = (kind) => {
    const key = kind + ' @ ' + where();
    counts.set(key, (counts.get(key) || 0) + 1);
    // A page stuck in one long run of script never lets the timer below fire; report
    // from here as well, so the call that loops still shows in the log.
    if (++calls % 2000 === 0 && Date.now() - lastReport > 3000) report('preso');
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
  wrap(document, 'elementFromPoint', 'elementFromPoint');
  wrap(document, 'elementsFromPoint', 'elementsFromPoint');
  wrap(window.Range && Range.prototype, 'getBoundingClientRect', 'Range.getBoundingClientRect');
  wrap(window, 'scrollTo', 'scrollTo');
  wrap(window, 'scrollBy', 'scrollBy');
  wrap(HTMLElement.prototype, 'focus', 'focus');
  wrap(window.Promise && Promise.prototype, 'then', 'Promise.then');
  wrap(window.EventTarget && EventTarget.prototype, 'dispatchEvent', 'dispatchEvent');
  for (const name of ['offsetWidth', 'offsetHeight', 'offsetTop', 'offsetLeft', 'offsetParent', 'innerText']) wrapGetter(HTMLElement.prototype, name);
  for (const name of ['scrollX', 'scrollY', 'pageXOffset', 'pageYOffset', 'innerWidth', 'innerHeight']) {
    const d = Object.getOwnPropertyDescriptor(window, name);
    if (d && d.get) Object.defineProperty(window, name, { ...d, get() { hit(name); return d.get.call(this); } });
  }
  for (const name of ['clientWidth', 'clientHeight', 'scrollTop', 'scrollLeft', 'scrollWidth', 'scrollHeight']) wrapGetter(Element.prototype, name);
  for (const name of ['MutationObserver', 'ResizeObserver', 'IntersectionObserver']) wrapCallback(name);
  const missing = ['requestIdleCallback', 'scheduler', 'Notification', 'cookieStore'].filter((n) => !(n in window))
    .concat('checkVisibility' in Element.prototype ? [] : ['Element.checkVisibility']);
  console.log('nimbo-sonda ausentes: ' + missing.join(', '));
  function report(how) {
    lastReport = Date.now();
    const top = [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
    counts.clear();
    for (const [key, n] of top) console.log('nimbo-sonda ' + Math.round((Date.now() - start) / 1000) + 's ' + (how || '') + ' ' + n + 'x ' + key);
  }
  every(() => report('timer'), 3000);
})();
