// What veree-codegen-web's driver.mjs does with its stand-in for the DOM,
// on a real page: print the page as a tree, then again after each action
// of `text`. The body of an async function that gives the text printed.
const app = document.getElementById('app');
const lines = [];
const WITH_TEXT = ['p', 'button', 'a', 'pre'];

function show(e, depth) {
  const pad = '  '.repeat(depth);
  if (e.nodeType === Node.TEXT_NODE) {
    lines.push(`${pad}${JSON.stringify(e.data)}`);
    return;
  }
  const tag = e.tagName.toLowerCase();
  const attrs = [...e.attributes]
    .filter((a) => a.name !== 'type')
    .map((a) => ` ${a.name}=${JSON.stringify(a.value)}`);
  const focused = document.activeElement === e ? ' (focused)' : '';
  const own = WITH_TEXT.includes(tag);
  let shown = own ? ` ${JSON.stringify(e.textContent)}` : '';
  if (tag === 'input') shown = ` value=${JSON.stringify(e.value)}`;
  lines.push(`${pad}${tag}${attrs.join('')}${shown}${focused}`);
  if (!own) for (const c of e.childNodes) show(c, depth + 1);
}

function print(title) {
  lines.push(`--- ${title}`);
  for (const c of app.childNodes) show(c, 0);
}

const field = (label) =>
  [...app.querySelectorAll('label')].find((l) => l.firstChild.data === label)?.querySelector('input');

// Run `act`, which goes to another place in the page, and wait for it.
async function going(act) {
  const moved = new Promise((done) => {
    window.addEventListener('hashchange', done, { once: true });
    setTimeout(done, 1000);
  });
  act();
  await moved;
}

// WebKit may say the page is loaded just before it runs the page's script.
const began = performance.now();
while (app.childNodes.length === 0) {
  if (performance.now() - began > 10000) throw new Error('the page drew nothing');
  await new Promise((done) => setTimeout(done, 5));
}
// As the other drivers say that an action cannot be done.
const stop = (line, why) => `${lines.join('\n')}\n--- ${line}: ${why}\n`;
print('start');
for (const line of text.split('\n').map((l) => l.trim()).filter(Boolean)) {
  const [verb, ...rest] = line.split(' ');
  const arg = rest.join(' ');
  if (verb === 'click') {
    const e = [...app.querySelectorAll('button, a')].find((b) => b.textContent === arg);
    if (!e) return stop(line, 'nothing to click');
    if (e.tagName === 'A') await going(() => e.click());
    else e.click();
  } else if (verb === 'type') {
    const [label, ...typed] = arg.split(': ');
    if (!field(label)) return stop(line, `no field labelled ${label}`);
    // As a browser types: the character goes in, then the event.
    for (const ch of typed.join(': ')) {
      const now = field(label);
      now.focus();
      now.setRangeText(ch, now.value.length, now.value.length, 'end');
      now.dispatchEvent(new InputEvent('input', { bubbles: true, data: ch }));
    }
  } else if (verb === 'go') {
    await going(() => { location.hash = arg; });
  }
  print(line);
}
return `${lines.join('\n')}\n`;
