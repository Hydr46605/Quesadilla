const ink = '#100e12';
const faces = [[4], [0, 8], [0, 4, 8], [0, 2, 6, 8], [0, 2, 4, 6, 8], [0, 2, 3, 5, 6, 8]];

const columns = 46,
  rows = 30;
const colors = ['#fffbf0', '#fff1df', '#ffdccd', '#ffacac', '#ff7d8f'];

function typesetter(rust: string) {
  const source = [...rust.replace(/\s+/g, ' ')];
  const alphabet = [...new Set(source)];
  const glyphs = source.map((char) => alphabet.indexOf(char) * 28);
  const atlas = document.createElement('canvas');
  atlas.width = alphabet.length * 28;
  atlas.height = (colors.length * 2 + 1) * 40;
  const pen = atlas.getContext('2d')!;
  pen.font = 'bold 39px monospace';
  pen.textAlign = 'center';
  function strip(index: number, background: string, foreground: string) {
    pen.fillStyle = background;
    pen.fillRect(0, index * 40, atlas.width, 40);
    pen.fillStyle = foreground;
    alphabet.forEach((char, i) => pen.fillText(char, i * 28 + 14, index * 40 + 33, 27));
  }
  strip(0, ink, '#33262c');
  colors.forEach((color, i) => {
    strip(i * 2 + 1, color, '#89414c');
    strip(i * 2 + 2, '#621930', color);
  });
  const tones = Array.from({ length: columns * rows }, (_, i) => {
    const col = i % columns,
      row = Math.floor(i / columns);
    const wave = 0.5 + 0.5 * Math.sin(col * 0.322 + row * 0.36);
    const tone = Math.min(4, Math.floor(wave * 1.4 + 4 * (row / 27) ** 3));
    const aroundEyes = col >= 10 && col <= 33 && row >= 5 && row <= 17;
    const invert = !aroundEyes && Math.sin(col * 560 + row * 1140) > 0.95 - 0.34 * (row / 27.5) ** 2;
    return (tone * 2 + 1 + Number(invert)) * 40;
  });

  // Only the mask moves. Sample the centre of each cell to keep glyphs whole and upright.
  const mask = document.createElement('canvas');
  mask.width = columns * 3;
  mask.height = rows * 3;
  const pose = mask.getContext('2d', { willReadFrequently: true })!;
  // Keep the letters in place between reflows while the outline and eyes track every frame.
  const rowOrigins = new Int32Array(rows);
  let nextReflow = 0;
  function paint(ctx: CanvasRenderingContext2D, now: number, moving: boolean) {
    const reflow = !moving || now >= nextReflow;
    if (reflow) nextReflow = now + 200;
    const pixels = pose.getImageData(0, 0, mask.width, mask.height).data;
    const w = ctx.canvas.width / columns,
      h = ctx.canvas.height / rows;
    ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    let offset = 0;
    for (let row = 0; row < rows; row++) {
      let first = true;
      const top = Math.round(row * h),
        height = Math.round((row + 1) * h) - top;
      for (let col = 0; col < columns; col++) {
        const pixel = ((row * 3 + 1) * mask.width + col * 3 + 1) * 4;
        if (pixels[pixel + 3] < 128) continue;
        if (reflow && first) rowOrigins[row] = offset - col;
        first = false;
        offset++;
        const shade = pixels[pixel] < 128 ? 0 : tones[row * columns + col];
        const left = Math.round(col * w);
        ctx.drawImage(
          atlas,
          glyphs[(rowOrigins[row] + col + glyphs.length) % glyphs.length],
          shade,
          28,
          40,
          left,
          top,
          Math.round((col + 1) * w) - left,
          height,
        );
      }
    }
  }
  return { pose, paint };
}

type Expression = 'normal' | 'blink' | 'smile';

function openings(
  ctx: CanvasRenderingContext2D,
  value: number,
  expression: Expression,
  x: number,
  y: number,
) {
  ctx.fillStyle = '#000';
  const cut = (col: number, row: number, cols: number, rows: number) =>
    ctx.fillRect(col * 14 - 320, row * 20 - 280, cols * 14, rows * 20);
  if (!value) {
    const col = Math.round(1.6 * x),
      row = Math.round(y);
    for (const side of [16, 25]) {
      const top = row + (side === 16 ? 10 : 9);
      if (expression === 'smile') {
        cut(side + 1, top, 2, 1);
        cut(side, top + 1, 4, 1);
        cut(side - 1, top + 2, 2, 2);
        cut(side + 3, top + 2, 2, 2);
        continue;
      }
      const blink = expression === 'blink';
      cut(side + col, top + (blink ? 2 : 0), 4, blink ? 1 : 4);
      if (!blink) {
        cut(side + 1 + col, top - 1, 2, 1);
        cut(side + 1 + col, top + 4, 2, 1);
      }
    }
  } else {
    for (const pip of faces[value - 1]) {
      const col = 21 + ((pip % 3) - 1) * 8,
        row = 12 + (Math.floor(pip / 3) - 1) * 6;
      cut(col, row, 4, 3);
    }
  }
}

type Pose =
  | { kind: 'idle' }
  | { kind: 'smile'; start: number }
  | { kind: 'throw'; start: number; from: number; value: number }
  | { kind: 'result'; value: number }
  | { kind: 'return'; start: number; from: number; greet: boolean };

const spinTime = 760;
const returnTime = 390;

function toss(ctx: CanvasRenderingContext2D, pose: Extract<Pose, { kind: 'throw' | 'return' }>, now: number) {
  const returning = pose.kind === 'return';
  const t = Math.min(1, Math.max(0, (now - pose.start) / (returning ? returnTime : spinTime)));
  // Change the silhouette only edge-on, while the glyphs are folded out of sight.
  const turn = returning ? t : 3 * (1 - (1 - t) ** 2);
  const width = Math.cos(Math.PI * turn);
  const lift = returning
    ? 18 * Math.sin(Math.PI * t)
    : t < 0.72
      ? 51 * Math.sin((Math.PI * t) / 0.72)
      : 11 * Math.sin((Math.PI * (t - 0.72)) / 0.28);
  const landing = returning ? 0 : Math.max(0, 1 - Math.abs(t - 0.72) * 13);
  ctx.translate(0, -lift + landing * 14);
  ctx.rotate(returning ? -0.15 * (1 - t) : -0.15 - 0.23 * Math.sin(turn * 2.1) * (1 - t));
  ctx.scale(Math.max(0.025, Math.abs(width)) * (1 + 0.07 * landing), 1 - 0.12 * landing);
  if (turn < 0.5) return pose.from;
  if (returning) return 0;
  if (turn < 2.5) return ((pose.value + Math.round(turn)) % 6) + 1;
  return pose.value;
}

function greet(ctx: CanvasRenderingContext2D, elapsed: number) {
  const t = Math.min(1, Math.max(0, elapsed / 680));
  const hop = Math.sin(Math.PI * t);
  const stretch = Math.sin(4 * Math.PI * t) * (1 - t) * 0.09;
  ctx.translate(0, -31 * hop);
  ctx.rotate(Math.sin(2 * Math.PI * t) * 0.1);
  ctx.scale(1 + stretch, 1 - stretch);
}

export function startArcade() {
  const art = document.querySelector<HTMLElement>('.art')!;
  const hero = art.closest('section')!;
  const canvas = art.querySelector('canvas')!;
  const display = canvas.getContext('2d');
  if (!display) return;
  const pet = art.querySelector('button')!;
  const roll = document.querySelector<HTMLButtonElement>('.throw')!;
  const output = roll.querySelector('output')!;
  let it = document.documentElement.lang === 'it';
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const shape = new Path2D(art.querySelector('path')!.getAttribute('d')!);
  const square = new Path2D();
  square.roundRect(116, 70, 408, 408, 54);
  const { pose: ctx, paint } = typesetter(canvas.dataset.code!);
  let pose: Pose = { kind: 'idle' };
  let reset = 0;
  let frame = 0,
    visible = false,
    dx = 0,
    dy = 0,
    x = 0,
    y = 0;
  const start = performance.now();
  const draw = (now: number) => {
    frame = 0;
    if (!visible || document.hidden) return;
    const still = reduced.matches;
    const t = still ? 0 : (now - start) / 1000;
    if (pose.kind === 'throw' && (still || now - pose.start >= spinTime)) showResult(pose.value);
    if (pose.kind === 'return' && (still || now - pose.start >= returnTime)) rest(pose.greet);
    x += (dx - x) * 0.18;
    y += (dy - y) * 0.18;
    ctx.setTransform(3 / 14, 0, 0, 3 / 20, 0, 0);
    ctx.clearRect(0, 0, columns * 14, rows * 20);
    ctx.translate(320, 280);
    let value = 0;
    let expression: Expression = 'normal';
    let moving = false;
    if (pose.kind === 'throw' || pose.kind === 'return') {
      value = toss(ctx, pose, now);
      moving = true;
    } else if (pose.kind === 'result') {
      value = pose.value;
      ctx.rotate(-0.15);
    } else if (pose.kind === 'smile') {
      expression = 'smile';
      if (!still) greet(ctx, now - pose.start);
      moving = now - pose.start < 680;
    } else {
      ctx.translate(x * 15, y * 10 + Math.sin(Math.min(t, 4) * Math.PI) * 10);
      ctx.rotate(x * 0.085);
      if (t > 2.2 && t < 2.33) expression = 'blink';
      moving = t < 4 || Math.abs(dx - x) + Math.abs(dy - y) > 0.001;
    }
    ctx.save();
    ctx.translate(-320, -280);
    const body = value ? square : shape;
    ctx.fillStyle = '#fff';
    ctx.fill(body);
    ctx.clip(body);
    ctx.translate(320, 280);
    openings(ctx, value, expression, x, y);
    ctx.restore();
    paint(display, now, moving && !still);
    art.classList.add('ready');
    if (!still && moving) requestDraw();
  };
  function requestDraw() {
    if (!frame) frame = requestAnimationFrame(draw);
  }
  function rest(smile: boolean) {
    window.clearTimeout(reset);
    pose = smile ? { kind: 'smile', start: performance.now() } : { kind: 'idle' };
    if (smile) reset = window.setTimeout(() => rest(false), 1550);
    pet.setAttribute('aria-label', it ? 'Saluta Quesadilla' : 'Say hi to Quesadilla');
    roll.removeAttribute('aria-disabled');
    requestDraw();
  }
  function returnToSprite(greeting: boolean) {
    if (pose.kind !== 'result') return;
    window.clearTimeout(reset);
    pose = { kind: 'return', from: pose.value, start: performance.now(), greet: greeting };
    output.value = '';
    roll.removeAttribute('aria-label');
    roll.setAttribute('aria-disabled', 'true');
    requestDraw();
  }
  function labelResult(value: number) {
    output.value = it ? `È uscito ${value}!` : `You rolled ${value}!`;
    roll.setAttribute('aria-label', it ? 'Tira di nuovo' : 'Roll again');
    pet.setAttribute('aria-label', it ? 'Torna a Quesadilla' : 'Bring back Quesadilla');
  }
  document.addEventListener('quesadilla:language', () => {
    it = document.documentElement.lang === 'it';
    if (pose.kind === 'result') labelResult(pose.value);
    else pet.setAttribute('aria-label', it ? 'Saluta Quesadilla' : 'Say hi to Quesadilla');
  });
  function showResult(value: number) {
    pose = { kind: 'result', value };
    labelResult(value);
    roll.removeAttribute('aria-disabled');
    reset = window.setTimeout(() => returnToSprite(false), 3000);
  }
  function sayHi() {
    if (pose.kind === 'result') return returnToSprite(true);
    if (pose.kind === 'throw' || pose.kind === 'return' || pose.kind === 'smile') return;
    rest(true);
  }
  function play() {
    if (pose.kind === 'throw' || pose.kind === 'return') return;
    window.clearTimeout(reset);
    const from = pose.kind === 'result' ? pose.value : 0;
    pose = { kind: 'throw', from, start: performance.now(), value: Math.floor(Math.random() * 6) + 1 };
    roll.setAttribute('aria-disabled', 'true');
    roll.removeAttribute('aria-label');
    output.value = '';
    requestDraw();
  }
  new ResizeObserver(() => {
    const ratio = Math.min(Math.max(devicePixelRatio, 1.75), 3);
    canvas.width = Math.round(canvas.clientWidth * ratio);
    canvas.height = Math.round(canvas.clientHeight * ratio);
    requestDraw();
  }).observe(canvas);
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    requestDraw();
  }).observe(hero);
  document.addEventListener('visibilitychange', requestDraw);
  reduced.addEventListener('change', () => {
    x = y = dx = dy = 0;
    requestDraw();
  });
  hero.addEventListener('pointermove', (event) => {
    if (reduced.matches || event.pointerType === 'touch') return;
    const b = canvas.getBoundingClientRect();
    dx = Math.tanh((event.clientX - b.x - b.width / 2) / 120);
    dy = Math.tanh((event.clientY - b.y - b.height / 2) / 120);
    requestDraw();
  });
  hero.addEventListener('pointerleave', () => {
    dx = dy = 0;
    requestDraw();
  });
  pet.addEventListener('click', sayHi);
  roll.addEventListener('click', play);
  pet.hidden = roll.hidden = false;
}
