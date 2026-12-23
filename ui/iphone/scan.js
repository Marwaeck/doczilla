// Rechnen für den Scanner: Blatt finden, geradeziehen, Papier weiß machen. Ohne Oberfläche, damit es sich einzeln prüfen lässt.
// Bilder haben die Form {data, width, height} mit vier Werten je Bildpunkt. Ecken zählen von 0 bis 1,
// im Uhrzeigersinn ab links oben: [[x, y], [x, y], [x, y], [x, y]].

/** Helligkeit eines Bildes, verkleinert auf höchstens `side` Punkte an der langen Seite */
export function shrink({ data, width, height }, side = 240) {
  const step = Math.max(1, Math.max(width, height) / side), w = Math.floor(width / step), h = Math.floor(height / step), gray = new Float32Array(w * h);
  const taps = Math.min(3, Math.max(1, Math.round(step)));
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let sum = 0;
    for (let j = 0; j < taps; j++) for (let i = 0; i < taps; i++) {
      const at = 4 * (Math.min(height - 1, Math.floor((y + (j + 0.5) / taps) * step)) * width + Math.min(width - 1, Math.floor((x + (i + 0.5) / taps) * step)));
      sum += 0.3 * data[at] + 0.59 * data[at + 1] + 0.11 * data[at + 2];
    }
    gray[y * w + x] = sum / (taps * taps);
  }
  return { gray, w, h };
}

function blur(gray, w, h) {
  const out = new Float32Array(gray.length), row = new Float32Array(gray.length);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) row[y * w + x] = (gray[y * w + Math.max(0, x - 1)] + 2 * gray[y * w + x] + gray[y * w + Math.min(w - 1, x + 1)]) / 4;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) out[y * w + x] = (row[Math.max(0, y - 1) * w + x] + 2 * row[y * w + x] + row[Math.min(h - 1, y + 1) * w + x]) / 4;
  return out;
}

const cross = (a, b) => {
  const d = a.cos * b.sin - b.cos * a.sin;
  return Math.abs(d) < 0.2 ? null : [(a.rho * b.sin - b.rho * a.sin) / d, (a.cos * b.rho - b.cos * a.rho) / d];
};

/** Sucht das Blatt: kräftige Kanten, daraus gerade Linien, daraus das Viereck mit den am besten belegten Seiten. Sonst null. */
export function findSheet(image, side = 240) {
  const small = shrink(image, side);
  // Helles Papier auf hellem Tisch hat schwächere Kanten als seine eigene Schrift.
  return search(small, 0.88) || search(small, 0.7);
}

function search({ gray: raw, w, h }, share) {
  const gray = blur(blur(raw, w, h), w, h);
  const force = new Float32Array(w * h), angle = new Float32Array(w * h), all = [];
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const at = y * w + x, gx = gray[at + 1] - gray[at - 1], gy = gray[at + w] - gray[at - w];
    force[at] = Math.hypot(gx, gy);
    angle[at] = Math.atan2(gy, gx);
    all.push(force[at]);
  }
  const limit = Math.max(3, all.sort((a, b) => a - b)[Math.floor(all.length * share)]);
  // Linien zählen: Jede Kante stimmt nur für Richtungen, die zu ihr passen.
  const turns = 120, reach = Math.ceil(Math.hypot(w, h)), votes = new Float32Array(turns * (2 * reach + 1));
  const cos = Array.from({ length: turns }, (_, t) => Math.cos((t * Math.PI) / turns)), sin = Array.from({ length: turns }, (_, t) => Math.sin((t * Math.PI) / turns));
  for (let y = 1; y < h - 1; y++) for (let x = 1; x < w - 1; x++) {
    const at = y * w + x;
    if (force[at] < limit) continue;
    const near = Math.round((angle[at] / Math.PI) * turns);
    for (let t = near - 3; t <= near + 3; t++) {
      const turn = ((t % turns) + turns) % turns;
      votes[turn * (2 * reach + 1) + Math.round(x * cos[turn] + y * sin[turn]) + reach] += Math.min(force[at], 4 * limit);
    }
  }
  const upright = [], flat = [];
  for (let n = 0; n < 24; n++) {
    let best = 0, at = -1;
    for (let i = 0; i < votes.length; i++) if (votes[i] > best) { best = votes[i]; at = i; }
    if (at < 0 || best < limit * Math.min(w, h) * 0.15) break;
    const turn = Math.floor(at / (2 * reach + 1)), rho = (at % (2 * reach + 1)) - reach;
    (Math.abs(cos[turn]) > 0.707 ? upright : flat).push({ cos: cos[turn], sin: sin[turn], rho });
    // Nachbarn derselben Linie löschen, auch über den Sprung von 180 auf 0 Grad hinweg
    for (let dt = -6; dt <= 6; dt++) for (let dr = -5; dr <= 5; dr++) {
      let t = turn + dt, r = rho + dr;
      if (t < 0) { t += turns; r = -r; } else if (t >= turns) { t -= turns; r = -r; }
      if (Math.abs(r) <= reach) votes[t * (2 * reach + 1) + r + reach] = 0;
    }
  }
  const proof = (a, b, line) => {
    const n = Math.max(8, Math.round(Math.hypot(b[0] - a[0], b[1] - a[1]) / 3));
    let hits = 0;
    for (let i = 0; i <= n; i++) {
      const x = a[0] + ((b[0] - a[0]) * i) / n, y = a[1] + ((b[1] - a[1]) * i) / n;
      let found = 0;
      for (let d = -2; d <= 2 && !found; d++) {
        const px = Math.round(x + d * line.cos), py = Math.round(y + d * line.sin);
        if (px < 1 || py < 1 || px >= w - 1 || py >= h - 1) continue;
        const at = py * w + px;
        if (force[at] >= limit * 0.6 && Math.abs(Math.cos(angle[at]) * line.cos + Math.sin(angle[at]) * line.sin) > 0.85) found = 1;
      }
      hits += found;
    }
    return hits / (n + 1);
  };
  let best = null, score = 0;
  const pairs = (list) => list.slice(0, 9).flatMap((a, i, all) => all.slice(i + 1).map((b) => [a, b]));
  for (const [a, b] of pairs(flat)) for (const [c, d] of pairs(upright)) {
    const points = [[a, c], [a, d], [b, d], [b, c]].map(([one, other]) => cross(one, other));
    if (points.some((p) => !p || p[0] < -w * 0.03 || p[1] < -h * 0.03 || p[0] > w * 1.03 || p[1] > h * 1.03)) continue;
    const size = Math.abs(area(points)) / (w * h);
    if (size < 0.12 || !convex(points)) continue;
    const sides = [proof(points[0], points[1], a), proof(points[1], points[2], d), proof(points[2], points[3], b), proof(points[3], points[0], c)];
    const least = Math.min(...sides);
    if (least < 0.45) continue;
    const value = (least + sides.reduce((sum, s) => sum + s, 0) / 4) * Math.pow(size, 0.35);
    if (value > score) { score = value; best = points; }
  }
  if (!best) return best;
  // Ein Hauch nach innen, damit kein Streifen vom Tisch am Rand der Seite bleibt
  const [mx, my] = [0, 1].map((k) => best.reduce((sum, p) => sum + p[k], 0) / 4), inward = 0.985;
  return order(best.map(([x, y]) => [mx + (x - mx) * inward, my + (y - my) * inward]).map(([x, y]) => [Math.min(1, Math.max(0, x / w)), Math.min(1, Math.max(0, y / h))]));
}

const area = (p) => p.reduce((sum, [x, y], i) => { const [u, v] = p[(i + 1) % p.length]; return sum + x * v - u * y; }, 0) / 2;

export function convex(p) {
  const signs = p.map((a, i) => { const b = p[(i + 1) % 4], c = p[(i + 2) % 4]; return Math.sign((b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])); });
  return signs[0] !== 0 && signs.every((s) => s === signs[0]);
}

/** Bringt Ecken in die Reihenfolge links oben, rechts oben, rechts unten, links unten. */
export function order(points) {
  const [cx, cy] = [0, 1].map((k) => points.reduce((sum, p) => sum + p[k], 0) / 4);
  const round = [...points].sort((a, b) => Math.atan2(a[1] - cy, a[0] - cx) - Math.atan2(b[1] - cy, b[0] - cx));
  const first = round.reduce((best, p, i) => (p[0] + p[1] < round[best][0] + round[best][1] ? i : best), 0);
  return round.map((_, i) => round[(first + i) % 4]);
}

/** Zieht das Viereck zu einem geraden Blatt auf. `side`: längste Seite des Ergebnisses. */
export function flatten({ data, width, height }, corners, side = 2400) {
  const p = corners.map(([x, y]) => [x * (width - 1), y * (height - 1)]), far = (a, b) => Math.hypot(p[a][0] - p[b][0], p[a][1] - p[b][1]);
  let w = Math.max(far(0, 1), far(3, 2)), h = Math.max(far(0, 3), far(1, 2));
  const scale = Math.min(1, side / Math.max(w, h));
  w = Math.max(16, Math.round(w * scale)); h = Math.max(16, Math.round(h * scale));
  // Abbildung vom Einheitsquadrat auf das Viereck
  const [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = p, sx = x0 - x1 + x2 - x3, sy = y0 - y1 + y2 - y3;
  const dx1 = x1 - x2, dx2 = x3 - x2, dy1 = y1 - y2, dy2 = y3 - y2, d = dx1 * dy2 - dx2 * dy1, g = (sx * dy2 - dx2 * sy) / d, k = (dx1 * sy - sx * dy1) / d;
  const a = x1 - x0 + g * x1, b = x3 - x0 + k * x3, c = y1 - y0 + g * y1, e = y3 - y0 + k * y3, out = new Uint8ClampedArray(w * h * 4);
  for (let y = 0, to = 0; y < h; y++) {
    const v = y / (h - 1);
    for (let x = 0; x < w; x++, to += 4) {
      const u = x / (w - 1), z = 1 / (g * u + k * v + 1), px = Math.min(width - 1.001, Math.max(0, (a * u + b * v + x0) * z)), py = Math.min(height - 1.001, Math.max(0, (c * u + e * v + y0) * z));
      const ix = px | 0, iy = py | 0, fx = px - ix, fy = py - iy, at = 4 * (iy * width + ix), below = at + 4 * width;
      for (let n = 0; n < 3; n++) out[to + n] = (data[at + n] * (1 - fx) + data[at + 4 + n] * fx) * (1 - fy) + (data[below + n] * (1 - fx) + data[below + 4 + n] * fx) * fy;
      out[to + 3] = 255;
    }
  }
  return { data: out, width: w, height: h };
}

/** Dreht um Vielfache von 90 Grad im Uhrzeigersinn. */
export function rotate(image, turn) {
  turn = ((turn % 360) + 360) % 360;
  if (!turn) return image;
  const { width: w, height: h } = image, from = new Uint32Array(image.data.buffer, image.data.byteOffset, w * h), flip = turn !== 180, W = flip ? h : w, H = flip ? w : h, to = new Uint32Array(W * H);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const at = turn === 90 ? x * W + (W - 1 - y) : turn === 180 ? (H - 1 - y) * W + (W - 1 - x) : (H - 1 - x) * W + y;
    to[at] = from[y * w + x];
  }
  return { data: new Uint8ClampedArray(to.buffer), width: W, height: H };
}

/**
 * Macht das Papier weiß und nimmt Schatten heraus, Farben bleiben. mode: 'doc', 'gray' oder 'photo' (unverändert).
 * Der Untergrund wird je Kachel aus den hellen Bildpunkten geschätzt und dazwischen weich verteilt.
 */
export function clean(image, mode) {
  if (mode === 'photo') return image;
  const { data, width: w, height: h } = image, tile = Math.max(16, Math.round(Math.max(w, h) / 60)), cols = Math.ceil(w / tile), rows = Math.ceil(h / tile);
  let paper = [0, 1, 2].map(() => new Float32Array(cols * rows));
  const bins = new Uint32Array(256);
  for (let n = 0; n < 3; n++) for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) {
    bins.fill(0);
    let count = 0;
    for (let y = r * tile; y < Math.min(h, (r + 1) * tile); y += 2) for (let x = c * tile; x < Math.min(w, (c + 1) * tile); x += 2) { bins[data[4 * (y * w + x) + n]]++; count++; }
    let level = 255, left = count * 0.2;
    while (level > 0 && (left -= bins[level]) > 0) level--;
    paper[n][r * cols + c] = level;
  }
  // Dunkle Kacheln (Bilder, dicke Balken) übernehmen den Untergrund aus der Umgebung.
  const spread = (list, pick) => { const out = new Float32Array(list.length); for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) { const near = []; for (let j = -2; j <= 2; j++) for (let i = -2; i <= 2; i++) near.push(list[Math.min(rows - 1, Math.max(0, r + j)) * cols + Math.min(cols - 1, Math.max(0, c + i))]); out[r * cols + c] = pick(near); } return out; };
  paper = paper.map((list) => spread(spread(list, (near) => near.sort((a, b) => a - b)[18]), (near) => near.reduce((sum, v) => sum + v, 0) / near.length));
  const out = new Uint8ClampedArray(data.length), curve = new Uint8ClampedArray(1024);
  // Knapp unter Papierweiß wird ganz weiß, dunkle Schrift etwas dunkler.
  for (let i = 0; i < 1024; i++) { const v = i / 1023 * 1.2; curve[i] = 255 * Math.min(1, Math.max(0, (v - 0.12) / 0.8)); }
  for (let y = 0; y < h; y++) {
    const fy = Math.min(rows - 1, Math.max(0, (y + 0.5) / tile - 0.5)), r = Math.min(rows - 1, fy | 0), r2 = Math.min(rows - 1, r + 1), ty = fy - r;
    for (let x = 0; x < w; x++) {
      const fx = Math.min(cols - 1, Math.max(0, (x + 0.5) / tile - 0.5)), c = Math.min(cols - 1, fx | 0), c2 = Math.min(cols - 1, c + 1), tx = fx - c, at = 4 * (y * w + x);
      for (let n = 0; n < 3; n++) {
        const p = paper[n], base = (p[r * cols + c] * (1 - tx) + p[r * cols + c2] * tx) * (1 - ty) + (p[r2 * cols + c] * (1 - tx) + p[r2 * cols + c2] * tx) * ty;
        out[at + n] = curve[Math.min(1023, (data[at + n] / Math.max(40, base) / 1.2) * 1023) | 0];
      }
      if (mode === 'gray') out[at] = out[at + 1] = out[at + 2] = 0.3 * out[at] + 0.59 * out[at + 1] + 0.11 * out[at + 2];
      out[at + 3] = 255;
    }
  }
  return { data: out, width: w, height: h };
}
