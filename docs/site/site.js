// The pages work without this file. It knows the system of the visitor, dyes the bird, moves the cord
// between two pictures, opens the warnings of that system, filters the list of plugins and copies commands and addresses.

const agent = navigator.userAgent;
const isPhone = /Android|iPhone|iPad|Mobile/.test(agent) || (/Macintosh/.test(agent) && navigator.maxTouchPoints > 1);
const system = /Windows/.test(agent) ? 'windows' : /Macintosh/.test(agent) ? 'macos' : /Linux x86_64/.test(agent) ? 'linux' : '';
const names = { windows: 'Windows', macos: 'macOS', linux: 'Linux' };

async function share(event) {
  event.preventDefault();
  const label = event.currentTarget.querySelector('b');
  const address = document.querySelector('link[rel=canonical]').href;
  try {
    if (navigator.share) await navigator.share({ title: document.title, url: address });
    else {
      await navigator.clipboard.writeText(address);
      label.textContent = 'Link copied';
    }
  } catch {
    // The person has closed the window of the system.
  }
}

for (const card of document.querySelectorAll('.card[data-windows]')) {
  const label = card.querySelector('b');
  if (isPhone) {
    label.textContent = 'Send to my computer';
    card.addEventListener('click', share);
  } else if (names[system]) {
    label.textContent = `Download for ${names[system]}`;
    card.href = card.dataset[system];
  }
}

// Among the three files only the one for this system keeps its cord.
if (names[system] && !isPhone) {
  for (const card of document.querySelectorAll(`.files .card:not([href*="-${system}-"])`)) card.querySelector('use').setAttribute('href', '#card-paper');
}

// Every click gives the bird the next dye, and the cord on the cards takes it on as well.
const hint = document.querySelector('.hint');
if (hint) {
  const dyes = JSON.parse(hint.dataset.dyes);
  const stops = document.querySelectorAll('#dye stop');
  let current = 0;
  let coming;
  let living;
  const paint = (which) => {
    current = which % dyes.length;
    stops.forEach((stop, i) => (stop.style.stopColor = dyes[current][i]));
    hint.parentElement.style.setProperty('--tail', dyes[current].at(-1));
  };
  // The living bird takes its next color itself and tells which one it is.
  const change = () => (living ? living.nextDye() : paint(current + 1));
  const stage = document.querySelector('.bird');
  stage.addEventListener('bird:dye', ({ detail }) => paint(detail.palette));
  // Something went wrong in the canvas, the drawing is there again.
  stage.addEventListener('bird:gone', () => {
    coming = living = undefined;
    stage.style.removeProperty('--head');
    stage.removeAttribute('data-gone');
    stage.closest('.hero').classList.remove('alive');
  });
  if (isPhone) hint.textContent = 'Tap the bird for other colors';
  hint.hidden = false;
  hint.parentElement.classList.add('dyes');
  hint.addEventListener('click', change);
  document.querySelector('.hero .touch').addEventListener('click', change);

  // What the living bird does on the first page. bird.js has painted it into its canvas and says so with `bird:ready`. Before that,
  // without WebAssembly and for people who want less motion, the drawing stays, and a click on it changes the colors as always.
  stage.addEventListener('bird:ready', async ({ detail: { bird } }) => {
    coming = bird;
    const hero = stage.closest('.hero');
    const card = hero.querySelector('.card');
    const rest = (seconds) => new Promise((ok) => setTimeout(ok, seconds * 1000));
    // The drawing lays its cord first. Then the bird takes its place, in the colors that somebody may have chosen meanwhile.
    bird.setPreset('plugged', { instant: true });
    bird.setPalette(current);
    await Promise.allSettled(hero.getAnimations({ subtree: true }).filter((move) => move.animationName === 'lay').map((move) => move.finished));
    await rest(0.2);
    // It can be gone again by now, and the drawing has to stay.
    if (coming !== bird) return;
    hero.classList.add('alive');
    living = bird;
    // One wave runs from the beak to the tail and says that these are strings.
    await rest(0.4);
    if (living !== bird) return;
    bird.playChord(2.6, 1.1, false);
    let touched = false;
    setTimeout(() => touched || bird.playChord(1.6, 1.3, true), 9000);

    // The cord of the card is tied to the tail, so the card plays from there.
    let played = 0;
    card.addEventListener('pointerenter', (event) => {
      if (event.pointerType !== 'mouse' || performance.now() - played < 1200) return;
      played = performance.now();
      bird.playChord(1.8, 0.6, true);
    });

    // Whoever shakes the strings for long makes a pin spring out, up to three. They fly back when the hand rests.
    let [way, lost, before, calm] = [0, 0, null, 0];
    const shake = (event) => {
      touched = true;
      if (event.pointerType !== 'mouse' || small.matches || flying) return;
      if (before) way = Math.max(0, way - (event.timeStamp - before.t) * 0.9) + Math.hypot(event.clientX - before.x, event.clientY - before.y) / (stage.offsetWidth / 860);
      before = { x: event.clientX, y: event.clientY, t: event.timeStamp };
      if (way > 2600 && lost < 3) {
        way = 0;
        bird.setLostPins(++lost);
      }
      clearTimeout(calm);
      calm = setTimeout(() => {
        [way, before] = [0, null];
        if (lost) bird.setLostPins((lost = 0));
      }, 2500);
    };
    const small = matchMedia('(max-width: 60rem)');
    let flying = false;
    stage.addEventListener('pointermove', shake);
    stage.addEventListener('pointerdown', () => (touched = true));

    // The download has begun, and the bird flies there too. When it is gone, `land` strings a new one on the same pins.
    card.addEventListener('click', () => {
      if (flying || !card.href.includes('/download/')) return;
      flying = true;
      bird.setLostPins((lost = 0));
      bird.fly();
    });
    stage.addEventListener('bird:air', async ({ detail: { head, up, flown } }) => {
      const [x, y, size] = head;
      stage.style.setProperty('--head', `translate(${((x - 453.1) / 860) * stage.offsetWidth}px, ${((y - 136.6) / 860) * stage.offsetWidth}px) scale(${size})`);
      if (up || !flown) return;
      stage.toggleAttribute('data-gone', true);
      await rest(1.2);
      bird.land();
      let laid = 0;
      while (laid < 1 && living) {
        await rest(0.25);
        ({ laid } = await bird.getState());
      }
      await rest(0.4);
      stage.style.removeProperty('--head');
      stage.removeAttribute('data-gone');
      flying = false;
    });
  });
}

// How long something moves, in milliseconds. People who asked for less motion get it at once.
const long = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 250);

// The cord goes along with the hand that pulls it. After a click somewhere else and with the keys it glides there first, and
// gets to the hand in the same time when the hand goes on meanwhile. A finger may only want to scroll the page, so the cord
// waits until it moves sideways or goes up again.
// style.css says where the cord hangs at first, that depends on the width of the window.
for (const input of document.querySelectorAll('.compare input')) {
  const frame = input.parentElement;
  const read = (name) => parseFloat(getComputedStyle(frame).getPropertyValue(name));
  let begins = 'keys';
  let mayScroll = false;
  let arrival = 0;
  let glide;
  const move = () => {
    const now = performance.now();
    const rest = read('--to') + read('--rest') - input.value;
    frame.style.setProperty('--to', input.value);
    // Whoever takes the cord itself has it at once, whoever presses far from it has to wait.
    if (begins) arrival = now + long() * (begins === 'keys' ? 1 : Math.min(1, Math.abs(rest) / 10));
    begins = '';
    glide?.cancel();
    if (arrival > now) glide = frame.animate({ '--rest': [rest, 0] }, { duration: arrival - now, easing: 'ease-out' });
  };
  input.value = read('--to');
  input.addEventListener('pointerdown', (event) => {
    begins = 'hand';
    mayScroll = event.pointerType !== 'mouse';
  });
  // Nothing else tells that a hand is gone again when it has changed nothing.
  input.addEventListener('keydown', () => (begins = 'keys'));
  input.addEventListener('input', () => {
    if (!mayScroll) move();
    mayScroll = false;
  });
  // The page scrolls now.
  input.addEventListener('pointercancel', () => (input.value = read('--to')));
  input.addEventListener('change', () => {
    if (+input.value !== read('--to')) move();
    begins = 'keys';
  });
}

// The warnings of the other systems are folded away.
for (const row of document.querySelectorAll('details[data-system]')) row.open = !system || row.dataset.system === system;

// A new picture is ready before it comes through, and the one before stays below it for that long. They all lie in the same
// place then, so the browser loads them as soon as that place is near.
for (const choice of document.querySelectorAll('.choice')) {
  const stack = choice.querySelector('.stack');
  const inputs = [...choice.querySelectorAll('input')];
  const chosen = () => stack.children[inputs.findIndex((input) => input.checked)];
  let shown = chosen();
  let fading;
  let latest = 0;
  const fade = async (next) => {
    next.classList.add('shown', 'coming');
    await next.animate({ opacity: [0, 1] }, { duration: long(), easing: 'ease-in-out' }).finished;
    shown.classList.remove('shown');
    next.classList.remove('coming');
    shown = next;
  };
  const change = async () => {
    const mine = ++latest;
    const next = chosen();
    await next.decode().catch(() => {});
    await fading;
    // Somebody may have chosen another one meanwhile, or the same one again.
    if (mine === latest && next !== shown) fading = fade(next);
  };
  shown.classList.add('shown');
  stack.classList.add('fades');
  choice.addEventListener('change', change);
  // Some browsers bring an earlier choice back after a reload, and only now.
  addEventListener('pageshow', change);
}

function copyButton(code, words) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'copy';
  button.textContent = words;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent.trim());
      button.textContent = 'Copied';
    } catch {
      button.textContent = 'Not copied';
    }
    setTimeout(() => (button.textContent = words), 2000);
  });
  return button;
}

// Browsers have no clipboard for a page from http. There the addresses stay in sight on phones too.
if (navigator.clipboard) {
  // In the manual these are the commands, not the examples of files.
  for (const code of document.querySelectorAll('.steps pre code, .manual pre code:is(.language-sh, .language-powershell)')) code.parentElement.after(copyButton(code, 'Copy'));
  for (const code of document.querySelectorAll('.addresses code')) {
    code.after(copyButton(code, 'Copy address'));
    code.closest('.addresses').classList.add('copied');
  }
}

const filter = document.querySelector('.filter');
if (filter) {
  const groups = [...document.querySelectorAll('.groups a')].map((link) => ({ link, table: document.querySelector(link.hash) }));
  const rows = [...document.querySelectorAll('.list tbody tr')].map((row) => ({ row, works: row.dataset.works.split(' '), text: row.textContent.toLowerCase() }));
  const output = filter.querySelector('output');
  const everything = [...output.childNodes];
  const show = () => {
    const words = filter.querySelector('[type=search]').value.toLowerCase().split(/\s+/).filter(Boolean);
    const on = filter.querySelector('[name=system]:checked').value;
    let count = 0;
    for (const { row, works, text } of rows) {
      const fits = (!on || works.includes(on)) && words.every((word) => text.includes(word));
      row.hidden = !fits;
      count += fits;
    }
    document.querySelector('.list').dataset.on = on;
    for (const { link, table } of groups) {
      const left = table.querySelectorAll('tbody tr:not([hidden])').length;
      table.hidden = link.hidden = !left;
      link.querySelector('span').textContent = left;
    }
    if (!on && !words.length) output.replaceChildren(...everything);
    else output.textContent = count > 1 ? `${count} plugins` : count ? 'One plugin' : 'No plugins match. Try another word.';
  };
  filter.addEventListener('input', show);
  filter.addEventListener('submit', (event) => event.preventDefault());
  show();
}

// Load the holiday snow only from December 15 through January 25, or when ?newyear=1 asks for it.
if (typeof location !== 'undefined' && document.head) {
  const flag = new URLSearchParams(location.search).get('newyear');
  const now = new Date();
  const month = now.getMonth() + 1;
  const day = now.getDate();
  const active = flag === '1' || (flag !== '0' && ((month === 12 && day >= 15) || (month === 1 && day <= 25)));
  if (active && !document.querySelector('script[src*="snow.js"]')) {
    const own = document.currentScript?.getAttribute('src') || document.querySelector('script[src*="site.js"]')?.getAttribute('src') || 'site.js';
    const snow = document.createElement('script');
    snow.src = own.replace(/site\.js(?=[?#]|$)/, 'snow.js');
    snow.async = true;
    document.head.appendChild(snow);
  }
}
