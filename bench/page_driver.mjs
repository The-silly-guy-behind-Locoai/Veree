// A test driver for pages made by `veree build --target web`: runs the
// page's script under Node.js with a small stand-in for the DOM, then
// prints the page as an indented tree, once at the start and again after
// each action. Usage: node driver.mjs PAGE.html [ACTIONS]
//
// ACTIONS is a file with one action per line:
//   click LABEL   click the first button or link whose text is LABEL
//   go #/Name     follow a link by hand
//   type LABEL: TEXT   type TEXT at the end of the field labelled LABEL
import { readFileSync } from 'node:fs';

class El {
  constructor(tag) {
    this.tag = tag;
    this.attrs = new Map();
    this.children = [];
    this.text = null;
    this.listeners = {};
    this.value = '';
  }
  setAttribute(k, v) { this.attrs.set(k, String(v)); }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  set textContent(t) { this.text = t; this.children = []; }
  get textContent() {
    return this.text ?? this.children.map((c) => (typeof c === 'string' ? c : c.textContent)).join('');
  }
  append(...c) { this.children.push(...c); }
  replaceChildren(...c) { this.children = c; }
  addEventListener(type, f) { (this.listeners[type] ??= []).push(f); }
  focus() { document.activeElement = this; }
  setSelectionRange(a, b) { this.selectionStart = a; this.selectionEnd = b; }
}

const app = new El('main');
const hashListeners = [];
globalThis.document = {
  createElement: (tag) => new El(tag),
  getElementById: () => app,
  activeElement: null,
};
globalThis.location = { hash: '' };
globalThis.window = {
  addEventListener: (type, f) => { if (type === 'hashchange') hashListeners.push(f); },
};

function show(e, depth, out) {
  const pad = '  '.repeat(depth);
  if (typeof e === 'string') {
    out.push(`${pad}${JSON.stringify(e)}`);
    return;
  }
  const attrs = [...e.attrs].filter(([k]) => k !== 'type').map(([k, v]) => ` ${k}=${JSON.stringify(v)}`);
  const focused = document.activeElement === e ? ' (focused)' : '';
  let text = e.text !== null ? ` ${JSON.stringify(e.text)}` : '';
  if (e.tag === 'input') text = ` value=${JSON.stringify(e.value)}`;
  out.push(`${pad}${e.tag}${attrs.join('')}${text}${focused}`);
  for (const c of e.children) show(c, depth + 1, out);
}

function print(title) {
  const out = [`--- ${title}`];
  for (const c of app.children) show(c, 0, out);
  console.log(out.join('\n'));
}

function find(e, label) {
  if ((e.tag === 'button' || e.tag === 'a') && e.textContent === label) return e;
  for (const c of e.children) {
    if (typeof c === 'string') continue;
    const hit = find(c, label);
    if (hit) return hit;
  }
  return null;
}

// The field inside the label whose text is `label`.
function findField(e, label) {
  if (e.tag === 'label' && e.children[0] === label) return e.children[1];
  for (const c of e.children) {
    if (typeof c === 'string') continue;
    const hit = findField(c, label);
    if (hit) return hit;
  }
  return null;
}

function go(hash) {
  location.hash = hash;
  for (const f of hashListeners) f();
}

const page = readFileSync(process.argv[2], 'utf8');
const start = page.indexOf('<script type="module">') + '<script type="module">'.length;
const script = page.slice(start, page.lastIndexOf('</script>'));
await import(`data:text/javascript,${encodeURIComponent(script)}`);
print('start');
const actions = process.argv[3] ? readFileSync(process.argv[3], 'utf8').split('\n') : [];
for (const line of actions.map((l) => l.trim()).filter(Boolean)) {
  const [verb, ...rest] = line.split(' ');
  const arg = rest.join(' ');
  if (verb === 'click') {
    const e = find(app, arg);
    if (!e) {
      console.log(`--- ${line}: nothing to click`);
      process.exit(1);
    }
    if (e.tag === 'a') go(e.getAttribute('href'));
    else for (const f of e.listeners.click ?? []) f();
  } else if (verb === 'type') {
    const [label, ...typed] = arg.split(': ');
    const field = findField(app, label);
    if (!field) {
      console.log(`--- ${line}: no field labelled ${label}`);
      process.exit(1);
    }
    // One input event per character, as a browser sends them.
    for (const ch of typed.join(': ')) {
      const now = findField(app, label);
      now.value += ch;
      now.selectionStart = now.selectionEnd = now.value.length;
      for (const f of now.listeners.input ?? []) f();
    }
  } else if (verb === 'go') {
    go(arg);
  }
  print(line);
}
