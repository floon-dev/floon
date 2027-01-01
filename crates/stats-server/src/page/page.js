// Draws the page from the numbers the server put into it: for each name a
// count for every day `from` the first to `today`, as days since 1970.

const { from, today, ...numbers } = JSON.parse(document.getElementById('numbers').textContent);

const APPS = ['terminal', 'android', 'ios'];
const NAMES = {
  terminal: 'Terminal',
  android: 'Android',
  ios: 'iPhone',
  linux: 'Linux',
  macos: 'macOS',
  'install-command': 'Install command',
  download: 'Download',
  apk: 'Android app from GitHub',
  'play-store': 'Google Play',
  'app-store': 'App Store',
  other: 'Other',
};

/** Above this many days, installs are summed up by week. */
const MOST_COLUMNS = 92;
/** A chart of fewer days says little. */
const FEWEST_DAYS = 7;
const MOST_BARS = 6;

// ---- numbers and days ------------------------------------------------------

const say = (count) => count.toLocaleString('en-US');
const date = (day, parts) => new Date(day * 864e5).toLocaleDateString('en-GB', { timeZone: 'UTC', ...parts });
const weekOf = (day) => day - ((day + 3) % 7);
const monthOf = (day) => day - (new Date(day * 864e5).getUTCDate() - 1);
const add = (counts) => counts.reduce((sum, count) => sum + count, 0);

/** The counts of the days `first` to `last`; none before floon counted. */
const between = (counts, first, last) =>
  Array.from({ length: last - first + 1 }, (_, at) => counts[first + at - from] ?? 0);

/** All names of `series` together. */
const total = (series, first, last) => add(Object.values(series).map((counts) => add(between(counts, first, last))));

// ---- elements --------------------------------------------------------------

function fill(element, attributes, children) {
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}
const html = (tag, attributes = {}, ...children) => fill(document.createElement(tag), attributes, children);
const svg = (tag, attributes = {}, ...children) =>
  fill(document.createElementNS('http://www.w3.org/2000/svg', tag), attributes, children);

/** Puts `children` below the title of card `id`, for what was there. */
function put(id, ...children) {
  const card = document.getElementById(id);
  card.querySelectorAll(':scope > :not(h2, h2 + p:not(.none))').forEach((old) => old.remove());
  card.append(...children);
}

// ---- right now -------------------------------------------------------------

function tiles() {
  const { users, weeks, months, installs } = numbers;
  const [week, month] = [weekOf(today), monthOf(today)];
  const [weekBefore, monthBefore] = [week - 7, monthOf(month - 1)];
  const tile = (title, count, note) =>
    html('article', { class: 'tile' }, html('h2', {}, title), html('strong', {}, say(count)), html('p', {}, note));
  /** What it is compared with, unless nothing was counted then. */
  const before = (series, first, last, name) =>
    last < from ? 'Nothing to compare yet' : `${say(total(series, first, last))} ${name}`;
  document.getElementById('tiles').append(
    tile('Installs', total(installs, from, today), `+${say(total(installs, today - 29, today))} in 30 days`),
    tile('Users today', total(users, today, today), before(users, today - 1, today - 1, 'yesterday')),
    tile('Users this week', total(weeks, week, today), before(weeks, weekBefore, week - 1, 'last week')),
    tile(
      `Users in ${date(today, { month: 'long' })}`,
      total(months, month, today),
      before(months, monthBefore, month - 1, `in ${date(monthBefore, { month: 'long' })}`),
    ),
  );
  document.getElementById('until').textContent = date(today, { day: 'numeric', month: 'long', year: 'numeric' });
}

// ---- what shows where one points -------------------------------------------

const tip = document.getElementById('tip');

function showTip(title, lines, x, y) {
  const line = ({ app, name, count }) =>
    html('div', { class: app }, html('span', { class: 'key' }), html('strong', {}, say(count)), name);
  tip.replaceChildren(html('p', {}, title), ...lines.map(line));
  tip.hidden = false;
  const { width, height } = tip.getBoundingClientRect();
  const beside = x + 16 + width > innerWidth - 8 ? x - 16 - width : x + 16;
  tip.style.transform = `translate(${Math.max(8, beside)}px, ${Math.max(8, y - height / 2)}px)`;
}

// ---- charts ----------------------------------------------------------------

/** Round steps up to at least `most`, four at the most. */
function steps(most) {
  const rough = Math.max(1, most / 4);
  const size = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 5, 10].map((times) => times * size).find((step) => step >= rough);
  return Array.from({ length: Math.max(1, Math.ceil(most / step)) + 1 }, (_, at) => at * step);
}

/**
 * A chart of `slots`, the days or weeks, each with its `title`, `label` and
 * whether it is still `open`, and of one line or column for each app.
 */
function chart(slots, apps, draw) {
  const host = html('div', { class: 'chart', tabindex: '0', role: 'group' });
  host.ariaLabel = 'Chart. The arrow keys go through it, the table below has the same numbers.';
  let at = null;
  let place = null;

  const lines = (slot) => {
    const each = apps.map(({ app, counts }) => ({ app, name: NAMES[app] ?? app, count: counts[slot] }));
    return each.length > 1 ? [...each, { app: 'more', name: 'Together', count: add(each.map((one) => one.count)) }] : each;
  };
  const point = (slot) => {
    at = slot;
    place?.mark(slot);
    if (slot === null) return void (tip.hidden = true);
    const box = host.getBoundingClientRect();
    const { title, open } = slots[slot];
    showTip(open ? `${title}, so far` : title, lines(slot), box.left + place.x(slot), box.top + box.height / 2.4);
  };

  const render = () => {
    if (!host.clientWidth) return;
    const size = { width: host.clientWidth, height: host.clientWidth < 480 ? 210 : 260 };
    place = draw(slots, apps, size);
    host.replaceChildren(place.picture);
    if (at !== null) point(at);
  };
  new ResizeObserver(render).observe(host);

  host.addEventListener('pointermove', (event) => {
    const x = event.clientX - host.getBoundingClientRect().left;
    const far = (slot) => Math.abs(place.x(slot) - x);
    point(slots.reduce((near, _, slot) => (far(slot) < far(near) ? slot : near), 0));
  });
  host.addEventListener('pointerleave', () => point(null));
  host.addEventListener('blur', () => point(null));
  host.addEventListener('keydown', (event) => {
    const last = slots.length - 1;
    const to = {
      ArrowLeft: Math.max(0, (at ?? last + 1) - 1),
      ArrowRight: Math.min(last, (at ?? last - 1) + 1),
      Home: 0,
      End: last,
      Escape: null,
    };
    if (!(event.key in to)) return;
    event.preventDefault();
    point(to[event.key]);
  });
  return host;
}

/** What lines and columns have in common: the grid, and what stands beside it. */
function frame(slots, most, { width, height }, x) {
  const ticks = steps(most);
  const left = 12 + 8 * say(ticks.at(-1)).length;
  const [right, top, bottom] = [8, 10, height - 28];
  const y = (count) => bottom - (count / ticks.at(-1)) * (bottom - top);
  const at = x(left, width - right);
  const picture = svg('svg', { viewBox: `0 0 ${width} ${height}`, height, 'aria-hidden': 'true' });
  for (const tick of ticks) {
    const line = Math.round(y(tick)) + 0.5;
    picture.append(
      svg('line', { class: 'grid', x1: left, x2: width, y1: line, y2: line }),
      svg('text', { x: left - 10, y: line + 4, 'text-anchor': 'end' }, say(tick)),
    );
  }
  // As many dates as fit, counted from the last.
  const apart = Math.max(1, Math.ceil(74 / ((width - left) / slots.length)));
  for (let slot = slots.length - 1; slot >= 0; slot -= apart) {
    const middle = at(slot);
    if (middle - 24 < left - 12) break;
    const end = middle + 24 > width;
    picture.append(
      svg('text', { x: end ? width : middle, y: height - 6, 'text-anchor': end ? 'end' : 'middle' }, slots[slot].label),
    );
  }
  return { picture, y, x: at, top, bottom };
}

function drawLines(slots, apps, size) {
  const most = Math.max(...apps.flatMap(({ counts }) => counts));
  const across = (left, right) => (slot) =>
    slots.length > 1 ? left + 6 + (slot / (slots.length - 1)) * (right - left - 6) : (left + right) / 2;
  const { picture, x, y, top, bottom } = frame(slots, most, size, across);
  const last = slots.length - 1;
  for (const { app, counts } of apps) {
    const path = (first, end) =>
      counts.slice(first, end + 1).map((count, at) => `${at ? 'L' : 'M'}${x(first + at)} ${y(count)}`).join('');
    picture.append(
      svg('g', { class: app },
        svg('path', { class: 'wash', d: `${path(0, last)}L${x(last)} ${bottom}L${x(0)} ${bottom}Z` }),
        svg('path', { class: 'stroke', d: path(0, last - 1) }),
        svg('path', { class: 'stroke open', d: path(Math.max(0, last - 1), last) })),
    );
  }
  const marks = svg('g');
  picture.append(marks);
  const mark = (slot) => {
    marks.replaceChildren();
    // Without a hand on it, the end of each line.
    const shown = slot ?? last;
    if (slot !== null) marks.append(svg('line', { class: 'cross', x1: x(slot), x2: x(slot), y1: top, y2: bottom }));
    for (const { app, counts } of apps)
      marks.append(svg('g', { class: app }, svg('circle', { class: 'dot', cx: x(shown), cy: y(counts[shown]), r: 5 })));
  };
  mark(null);
  return { picture, x, mark };
}

function drawColumns(slots, apps, size) {
  const sums = slots.map((_, slot) => add(apps.map(({ counts }) => counts[slot])));
  const across = (left, right) => (slot) => left + ((slot + 0.5) / slots.length) * (right - left);
  const { picture, x, y, bottom } = frame(slots, Math.max(...sums), size, across);
  const band = slots.length > 1 ? x(1) - x(0) : 24;
  const width = Math.max(1, Math.min(24, band - Math.max(2, band * 0.3)));
  const groups = slots.map((slot, at) => {
    const group = svg('g', { class: slot.open ? 'open' : '' });
    let below = 0;
    const there = apps.filter(({ counts }) => counts[at] > 0);
    there.forEach(({ app, counts }, nth) => {
      const [foot, head] = [y(below) - (nth ? 2 : 0), y((below += counts[at]))];
      const high = Math.max(1, foot - head);
      // Round where it ends, square where it stands.
      const r = nth === there.length - 1 ? Math.min(4, width / 2, high) : 0;
      const [l, t] = [x(at) - width / 2, foot - high];
      const d = `M${l} ${foot}V${t + r}q0 ${-r} ${r} ${-r}H${l + width - r}q${r} 0 ${r} ${r}V${foot}Z`;
      group.append(svg('g', { class: app }, svg('path', { class: 'column', d })));
    });
    picture.append(group);
    return group;
  });
  picture.append(svg('line', { class: 'grid', x1: x(0) - band / 2, x2: size.width, y1: bottom + 0.5, y2: bottom + 0.5 }));
  const mark = (slot) => groups.forEach((group, at) => group.classList.toggle('other', slot !== null && at !== slot));
  return { picture, x, mark };
}

/** Chart and table of `series` in card `id`. */
function card(id, series, slots, draw) {
  const known = APPS.filter((app) => series[app]);
  if (!known.length) return put(id, html('p', { class: 'none' }, 'Nothing yet'));
  const apps = known.map((app) => ({
    app,
    counts: slots.map(({ first, last }) => add(between(series[app], first, last))),
  }));
  const legend = html('ul', { class: 'legend' },
    ...known.map((app) => html('li', { class: app }, html('span', { class: 'key' }), NAMES[app])));
  const row = (tag, cells) => html('tr', {}, ...cells.map((cell) => html(tag, {}, cell)));
  const rows = slots.map(({ title }, slot) => {
    const counts = apps.map(({ counts }) => counts[slot]);
    return row('td', [title, ...(counts.length > 1 ? [...counts, add(counts)] : counts).map(say)]);
  });
  const names = known.map((app) => NAMES[app]);
  const table = html('table', {},
    html('thead', {}, row('th', [slots[0].first === slots[0].last ? 'Day' : 'Week of', ...names, ...(names.length > 1 ? ['Together'] : [])])),
    html('tbody', {}, ...rows.reverse()));
  put(id, ...(known.length > 1 ? [legend] : []), chart(slots, apps, draw),
    html('details', {}, html('summary', {}, 'As a table'), html('div', { class: 'scroll', tabindex: '0' }, table)));
}

// ---- comparing -------------------------------------------------------------

/** The names of `series`, as app/name, by how much they have. */
function bars(id, series, first, last, { shares = false } = {}) {
  const all = Object.entries(series)
    .map(([key, counts]) => {
      const [app, ...name] = key.split('/');
      return { app, name: name.join('/') || 'unknown', count: add(between(counts, first, last)) };
    })
    .filter(({ count }) => count > 0)
    .sort((a, b) => b.count - a.count);
  if (!all.length) return put(id, html('p', { class: 'none' }, 'Nothing yet'));
  const rest = all.length > MOST_BARS ? all.splice(MOST_BARS - 1) : [];
  if (rest.length) all.push({ app: 'more', name: `${rest.length} more`, count: add(rest.map(({ count }) => count)) });
  const whole = add(all.map(({ count }) => count));
  const most = Math.max(...all.map(({ count }) => count));
  const share = (count) => (count / whole < 0.01 ? '<1%' : `${Math.round((count / whole) * 100)}%`);
  const bar = (count) => {
    const long = html('div');
    long.style.width = `${(count / most) * 100}%`;
    return html('div', {}, long);
  };
  put(id, html('ul', { class: 'bars' }, ...all.map(({ app, name, count }) =>
    html('li', { class: app },
      html('span', {}, NAMES[name] ?? (id === 'versions' && app !== 'more' ? `${NAMES[app]} ${name}` : name)),
      ...(shares ? [html('b', { class: 'last' }, share(count))] : [html('b', {}, say(count)), html('i', {}, share(count))]),
      bar(count)))));
}

// ---- all of it, for the time that was chosen ---------------------------------

function show(range) {
  const first = Math.min(today - FEWEST_DAYS + 1, range === 'all' ? from : Math.max(from, today - range + 1));
  const days = Array.from({ length: today - first + 1 }, (_, at) => first + at).map((day) => ({
    first: day,
    last: day,
    open: day === today,
    title: date(day, { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' }),
    label: date(day, { day: 'numeric', month: 'short' }),
  }));
  const weeks = days.filter(({ first: day }) => day === weekOf(day) || day === first).map(({ first: day, label }) => ({
    first: day,
    last: Math.min(today, weekOf(day) + 6),
    open: weekOf(day) === weekOf(today),
    title: `Week of ${date(weekOf(day), { day: 'numeric', month: 'short', year: 'numeric' })}`,
    label,
  }));
  const byWeek = days.length > MOST_COLUMNS;
  document.querySelector('#installs h2').textContent = `Installs by ${byWeek ? 'week' : 'day'}`;
  card('users', numbers.users, days, drawLines);
  card('installs', numbers.installs, byWeek ? weeks : days, drawColumns);
  bars('sources', numbers.sources, first, today);
  bars('plugins', numbers.plugins, first, today);
  bars('systems', numbers.systems, first, today, { shares: true });
  bars('versions', numbers.versions, first, today, { shares: true });
}

tiles();
const ranges = document.getElementById('ranges');
const chosen = () => ranges.querySelector(':checked').value;
ranges.addEventListener('change', () => show(chosen()));
show(chosen());
