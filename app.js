const $ = selector => document.querySelector(selector);
const initial = $('#description').textContent;
const modeText = {
  settings: initial,
  ollama: 'Choose Ollama and enter the name of a model you installed. OpenDive sends the request and visible window text to the local Ollama service.',
  local: 'Run a compatible local API such as LM Studio on port 1234. Choose Local API and enter the model ID shown by your server.'
};

function select(selector, update) {
  const buttons = document.querySelectorAll(selector);
  for (const button of buttons) {
    button.addEventListener('click', () => {
      for (const other of buttons) {
        other.setAttribute('aria-pressed', String(other === button));
      }
      update(button);
    });
  }
}

select('[data-on]', button => {
  const on = button.dataset.on === 'true';
  $('#voice').src = on ? 'listening.png' : 'followup.png';
  $('#voice').alt = 'Listening to ' + button.textContent;
  $('#lamp').src = on ? 'circuit.png' : 'switch.png';
  $('#lamp').alt = on ? 'Closed circuit with a lit lamp' : 'Open switch with the lamp off';
});

select('[data-model]', button => {
  const name = button.dataset.model;
  $('#profile').src = name + '.png';
  $('#profile').alt = 'OpenDive settings for ' + button.textContent;
  $('#mode').textContent = name === 'settings' ? 'Private mode' : 'Start with --connected';
  $('#description').textContent = modeText[name] ||
    'Choose ' + button.textContent + ' and enter a model ID and your own API key. The provider receives your command and the selected window’s text or image. Microphone audio stays on your PC.';
});

$('#copy').addEventListener('click', async event => {
  const button = event.currentTarget;
  try {
    await navigator.clipboard.writeText($('#commands').textContent);
    button.textContent = 'Copied';
  } catch {
    const range = document.createRange();
    range.selectNodeContents($('#commands'));
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    button.textContent = 'Press Ctrl + C';
  }
  setTimeout(() => { button.textContent = 'Copy commands'; }, 2600);
});

$('#watch').href = '#film';
$('#watch').addEventListener('click', () => {
  $('video').play().catch(() => { $('video').focus(); });
});

const wave = $('#wave');
const ctx = wave.getContext('2d');
const reduce = matchMedia('(prefers-reduced-motion: reduce)');
let visible = true;
let frame;
function paint(time) {
  const w = wave.clientWidth;
  const h = wave.clientHeight;
  const ratio = Math.min(2, devicePixelRatio);
  if (wave.width !== Math.round(w * ratio) || wave.height !== Math.round(h * ratio)) {
    wave.width = Math.round(w * ratio);
    wave.height = Math.round(h * ratio);
  }
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.clearRect(0, 0, w, h);
  const phase = time / 4200;
  const tint = ctx.createLinearGradient(0, 0, w, 0);
  tint.addColorStop(0, '#068dff');
  tint.addColorStop(.26, '#009fbf');
  tint.addColorStop(.6, '#4788ff');
  tint.addColorStop(1, '#5045fe');
  ctx.strokeStyle = tint;
  for (let i = 0; i < 50; i++) {
    const q = i / 49;
    ctx.globalAlpha = .14 + .26 * (1 - q);
    ctx.beginPath();
    for (let x = 0; x <= w + 6; x += 6) {
      const u = x / w;
      const edge = (2 * u - 1) ** 2;
      const y = .69 + .22 * q - edge * .26 +
        .155 * Math.sin(8 * u + 2.4 * q + .6 * Math.sin(phase)) +
        .14 * Math.cos(11 * u - 1.8 * q + .8 * Math.cos(phase));
      ctx.lineTo(x, y * h);
    }
    ctx.stroke();
  }
  if (visible && !reduce.matches) frame = requestAnimationFrame(paint);
}
function refresh() {
  cancelAnimationFrame(frame);
  frame = requestAnimationFrame(paint);
}
new IntersectionObserver(([entry]) => {
  visible = entry.isIntersecting;
  refresh();
}).observe(wave);
window.addEventListener('resize', refresh);
reduce.addEventListener('change', refresh);
refresh();
