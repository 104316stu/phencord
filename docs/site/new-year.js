// New Year on the site, loaded from December 15 to January 25 only. It puts the New Year theme in front of the others and says where
// snow lies and what it looks like, in the attributes that snow.js reads. site.js loads snow.js, after this file has run.

// Where snow lies: a selector, the part of the upper edge from its left end, and how far the snow stays away from round corners.
// Cards are covered as far as their cord, the one of the first screen has it at the left end on small screens.
const small = matchMedia('(max-width: 60rem)').matches;
const PLACES = [
  ['.pinned', 0, 1, 0],
  ['.window', 0, 1, 7],
  ['.sheet', 0, 1, 0],
  ['.hero .card', small ? 82 / 336 : 0, small ? 1 : 252 / 336, 0],
  ['.card', 0, 252 / 336, 0],
];
// The strip has a left end of 63 points, two parts of 160 that fit to each other in any order, and a right end of 63. The edge
// lies 17 points below its upper border, and 3 points stick out on both sides. The file has two pixels for a point.
const [END, PART, HIGH, EDGE, OUT] = [126, 320, 62, 17, 3];

const random = (seed) => () => ((seed = (seed * 16807) % 2147483647) / 2147483647);

function drift(strip, width, next) {
  const canvas = document.createElement('canvas');
  [canvas.width, canvas.height] = [2 * width + 4 * OUT, HIGH];
  const pen = canvas.getContext('2d');
  const parts = Math.max(1, Math.round((width - 120) / 160));
  const at = (i) => END + Math.round((i * (canvas.width - 2 * END)) / parts);
  pen.drawImage(strip, 0, 0, END, HIGH, 0, 0, END, HIGH);
  for (let i = 0; i < parts; i++) pen.drawImage(strip, END + (next() < 0.5 ? 0 : PART), 0, PART, HIGH, at(i), 0, at(i + 1) - at(i), HIGH);
  pen.drawImage(strip, END + 2 * PART, 0, END, HIGH, canvas.width - END, 0, END, HIGH);
  return canvas;
}

function lie(strip) {
  const done = new Set();
  for (const [place, from, to, away] of PLACES) {
    for (const thing of document.querySelectorAll(place)) {
      const [left, right] = [thing.offsetWidth * from + away, thing.offsetWidth * (1 - to) + away];
      const width = Math.round(thing.offsetWidth - left - right);
      if (done.has(thing) || width < 150) continue;
      done.add(thing);
      const snow = drift(strip, width, random(done.size * 7 + 3)).toDataURL();
      Object.assign(thing.dataset, { snow, snowHeight: HIGH / 2, snowEdge: EDGE, snowLeft: left - OUT, snowRight: right - OUT, snowZ: 1, snowSeed: done.size });
    }
  }
  window.PhencordSnow?.instance?.refresh();
}

// The button at the foot has words. snow.js finds it by its attribute, makes it work and changes the words. The flake at the end of
// the menu presses it and says the same to people who cannot see it.
function buttons() {
  const [words, flake] = ['words', 'flake'].map((name) => {
    const button = document.createElement('button');
    [button.type, button.className] = ['button', `calm ${name}`];
    return button;
  });
  words.dataset.snowToggle = '';
  words.textContent = 'Stop the snow';
  flake.innerHTML = '<svg viewBox="-12 -12 24 24" aria-hidden="true"><path d="M0-9V9M-7.8-4.5 7.8 4.5M-7.8 4.5 7.8-4.5"/></svg>';
  const show = () => {
    flake.title = words.textContent;
    flake.setAttribute('aria-label', words.textContent);
    document.documentElement.toggleAttribute('data-no-snow', words.textContent.startsWith('Start'));
  };
  new MutationObserver(show).observe(words, { childList: true, characterData: true, subtree: true });
  flake.addEventListener('click', () => words.click());
  show();
  document.querySelector('.top nav').append(flake);
  document.querySelector('.foot nav').append(words);
}

// The New Year theme goes in front of the others, and on the first page it is the one that is shown. site.js runs after this file
// and finds it there.
function begin() {
  for (const choice of document.querySelectorAll('.choice')) {
    const [spools, stack] = [choice.querySelector('.spools'), choice.querySelector('.stack')];
    const place = [...spools.children].findIndex((label) => label.textContent.trim() === 'New Year');
    if (place < 1) continue;
    const [label, picture] = [spools.children[place], stack.children[place]];
    spools.prepend(label);
    stack.prepend(picture);
    if (document.querySelector('.hero')) label.querySelector('input').checked = true;
  }
}

begin();
buttons();
const strip = new Image();
strip.src = new URL('media/new-year/snow.webp', document.querySelector('link[href$="new-year.css"]').href).href;
strip.decode().then(() => lie(strip));
