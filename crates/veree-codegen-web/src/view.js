// The view runtime. VIEWS maps each view's name to its parameters' count,
// the functions giving its states' first values, and its nodes (see
// veree-codegen-web src/lib.rs for their shapes). Every function takes the
// names in scope as one array: the view's arguments, its states, then the
// variables of the `for` nodes around it. A view's `requires` hold of its
// arguments each time it is drawn, and its `invariants` of its states from
// the start and after each change; one that does not is a trap. After each click the whole page
// is drawn again; the states live in `store`, keyed by where each view is
// shown, so they survive the redraw.

const store = new Map();
let focusKey = null;
// Where the caret was in the text field being typed in.
let caret = null;

function view(name, args, key, out, keys) {
  const v = VIEWS[name];
  check(v.requires, args);
  let st = store.get(key);
  if (!st) {
    st = [];
    for (const f of v.states) st.push(f(args));
    check(v.invariants, st);
    store.set(key, st);
  }
  const ctx = { key, base: args.length, st, keep: v.invariants, keys, iters: [] };
  nodes(v.body, [...args, ...st], ctx, out);
}

function check(rules, args) {
  for (const [holds, failed] of rules) {
    if (!holds(args)) throw new VereeTrap(failed);
  }
}

function nodes(list, sc, ctx, out) {
  for (const n of list) node(n, sc, ctx, out);
}

function el(tag, style) {
  const e = document.createElement(tag);
  if (style) e.setAttribute('class', style);
  return e;
}

function node(n, sc, ctx, out) {
  const at = `${ctx.key}/${n.id}${ctx.iters.map((i) => `:${i}`).join('')}`;
  switch (n.k) {
    case 'text': {
      const e = el('p', n.s);
      e.textContent = dec.decode(n.v(sc));
      out.push(e);
      break;
    }
    case 'button': {
      const e = el('button', n.s);
      e.setAttribute('type', 'button');
      e.textContent = dec.decode(n.v(sc));
      // The handler takes each state as a reference [states, index].
      const args = sc.map((x, i) => {
        const j = i - ctx.base;
        return j >= 0 && j < ctx.st.length ? [ctx.st, j] : x;
      });
      e.addEventListener('click', () => {
        focusKey = at;
        guard(() => {
          n.on(args);
          check(ctx.keep, ctx.st);
        });
        render();
      });
      ctx.keys.set(at, e);
      out.push(e);
      break;
    }
    case 'input': {
      // A label around the field names it for screen readers.
      const label = el('label', 'v-input');
      const field = el('input', null);
      field.setAttribute('type', 'text');
      field.value = dec.decode(ctx.st[n.state]);
      field.addEventListener('input', () => {
        ctx.st[n.state] = enc.encode(field.value);
        guard(() => check(ctx.keep, ctx.st));
        focusKey = at;
        caret = [field.selectionStart, field.selectionEnd];
        render();
      });
      label.append(dec.decode(n.v(sc)), field);
      ctx.keys.set(at, field);
      out.push(label);
      break;
    }
    case 'image': {
      const e = el('img', null);
      e.setAttribute('src', dec.decode(n.src(sc)));
      e.setAttribute('alt', dec.decode(n.alt(sc)));
      out.push(e);
      break;
    }
    case 'link': {
      const e = el('a', n.s);
      e.setAttribute('href', `#/${n.to}`);
      e.textContent = dec.decode(n.v(sc));
      ctx.keys.set(at, e);
      out.push(e);
      break;
    }
    case 'column':
    case 'row': {
      const e = el('div', [`v-${n.k}`, n.s].filter(Boolean).join(' '));
      if (n.gap !== null) e.setAttribute('style', `gap: ${n.gap}px`);
      const inner = [];
      nodes(n.c, sc, ctx, inner);
      e.append(...inner);
      out.push(e);
      break;
    }
    case 'if': {
      const hit = n.b.find(([cond]) => cond(sc));
      nodes(hit ? hit[1] : n.e, sc, ctx, out);
      break;
    }
    case 'for': {
      const items = [];
      if (n.hi) {
        for (let i = n.items(sc), hi = n.hi(sc); i < hi; i++) items.push(i);
      } else {
        items.push(...n.items(sc));
      }
      items.forEach((x, i) => {
        ctx.iters.push(i);
        nodes(n.c, [...sc, x], ctx, out);
        ctx.iters.pop();
      });
      break;
    }
    case 'use':
      view(n.view, n.a.map((f) => f(sc)), at, out, ctx.keys);
      break;
  }
}

// Run f; a trap replaces the page with its message.
let failure = null;
function guard(f) {
  try {
    f();
  } catch (e) {
    if (!(e instanceof VereeTrap)) throw e;
    failure = e.message;
  }
}

function render() {
  const root = document.getElementById('app');
  const route = location.hash.startsWith('#/') ? location.hash.slice(2) : '';
  const name = Object.hasOwn(VIEWS, route) && VIEWS[route].params === 0 ? route : 'App';
  const out = [];
  const keys = new Map();
  if (failure === null) guard(() => view(name, [], name, out, keys));
  if (failure !== null) {
    const e = el('pre', null);
    e.setAttribute('role', 'alert');
    e.textContent = failure;
    root.replaceChildren(e);
    return;
  }
  root.replaceChildren(...out);
  const again = focusKey && keys.get(focusKey);
  if (again) {
    again.focus();
    if (caret && again.setSelectionRange) again.setSelectionRange(...caret);
  }
  caret = null;
}

window.addEventListener('hashchange', () => {
  focusKey = null;
  render();
});
render();
