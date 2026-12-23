((needle, step) => {
  // Selects a match of `needle` and returns [its position from 1, number of matches].
  // `step`: 0 keeps the current match while the text still fits, 1 goes to the next, -1 back.
  const selection = getSelection(), root = document.body;
  if (!root || !selection) return [0, 0];
  if (!needle) { selection.removeAllRanges(); return [0, 0]; }
  const lower = (text) => { const low = text.toLowerCase(); return low.length === text.length ? low : text; };
  // Text in different blocks must not match together; inline elements such as <b> must.
  const blocks = new Map(), shown = new Map();
  const block = (element) => {
    if (blocks.has(element)) return blocks.get(element);
    const inline = element !== root && element.parentElement && getComputedStyle(element).display.startsWith("inline");
    const found = inline ? block(element.parentElement) : element;
    blocks.set(element, found);
    return found;
  };
  const visible = (element) => {
    if (!shown.has(element)) {
      shown.set(element, element.getClientRects().length > 0 && getComputedStyle(element).visibility === "visible");
    }
    return shown.get(element);
  };
  const nodes = [], starts = [];
  let text = "", last = null;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node; (node = walker.nextNode());) {
    const parent = node.parentElement;
    if (!parent || !node.data || !visible(parent)) continue;
    const container = block(parent);
    if (last && container !== last) text += "\n";
    last = container;
    nodes.push(node);
    starts.push(text.length);
    text += lower(node.data);
  }
  const wanted = lower(needle), matches = [];
  for (let at = text.indexOf(wanted); at >= 0 && matches.length < 9999; at = text.indexOf(wanted, at + wanted.length)) matches.push(at);
  if (!matches.length) { selection.removeAllRanges(); return [0, 0]; }

  let from = -1;
  if (selection.rangeCount) {
    const range = selection.getRangeAt(0), index = nodes.indexOf(range.startContainer);
    if (index >= 0) from = starts[index] + range.startOffset;
  }
  let chosen;
  if (step < 0) {
    chosen = matches.findLastIndex((at) => at < from);
    if (chosen < 0) chosen = matches.length - 1;
  } else {
    chosen = matches.findIndex((at) => (step ? at > from : at >= from));
    if (chosen < 0) chosen = 0;
  }
  const place = (at) => {
    let low = 0, high = starts.length - 1;
    while (low < high) { const middle = (low + high + 1) >> 1; if (starts[middle] <= at) low = middle; else high = middle - 1; }
    return [nodes[low], Math.min(at - starts[low], nodes[low].data.length)];
  };
  const [first, start] = place(matches[chosen]), [end, stop] = place(matches[chosen] + wanted.length - 1);
  selection.setBaseAndExtent(first, start, end, stop + 1);
  // Servo 0.9 reports no position for a range, so estimate it from the element that holds it.
  const distance = () => {
    const box = first.parentElement.getBoundingClientRect(), y = box.top + box.height * (start / first.data.length);
    return y < 0 || y > innerHeight - 24 ? y - innerHeight / 2 : 0;
  };
  if (distance()) first.parentElement.scrollIntoView({ block: "center" });
  if (distance()) scrollBy(0, distance());
  return [chosen + 1, matches.length];
})
