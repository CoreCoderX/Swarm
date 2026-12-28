// SVG geometry for the wavy progress indicators.
//
// The linear band is the constant-thickness region around a sine center line;
// a sine period is split into quarter-wavelength cubic segments using endpoint
// tangents so the outline stays smooth while remaining cheap to rebuild. The
// circular band samples a radial sine modulation around an arc (polyline with
// 128 segments per full turn, which is sub-pixel accurate at indicator sizes).

export interface WaveBand {
  readonly width: number;
  readonly height: number;
  readonly amplitude: number;
  readonly wavelength: number;
  readonly thickness: number;
  readonly phase: number;
}

export interface WaveArc {
  readonly radius: number;
  readonly amplitude: number;
  readonly waves: number;
  readonly thickness: number;
  /** Start angle in radians; 0 is 12 o'clock and positive angles run clockwise. */
  readonly startAngle: number;
  /** Arc length in radians. */
  readonly sweep: number;
  readonly phase?: number;
}

const TAU = Math.PI * 2;
const SEGMENTS_PER_TURN = 128;

function waveCenter(x: number, band: WaveBand): number {
  const angle = (TAU * (x - band.phase)) / band.wavelength;
  return band.height / 2 + band.amplitude * Math.sin(angle);
}

function waveSlope(x: number, band: WaveBand): number {
  const angle = (TAU * (x - band.phase)) / band.wavelength;
  return band.amplitude * (TAU / band.wavelength) * Math.cos(angle);
}

function sampleBoundaries(width: number, step: number): number[] {
  if (width <= 0 || step <= 0) {
    return [0];
  }
  const points: number[] = [0];
  let x = 0;
  while (x < width) {
    x = Math.min(x + step, width);
    points.push(x);
  }
  return points;
}

function coord(value: number, precision: number): string {
  const rounded = value.toFixed(precision);
  return Number(rounded) === 0 ? "0" : rounded;
}

/** Serializes the closed linear wavy band outline as an SVG path string. */
export function waveBandPath(band: WaveBand, precision = 1): string {
  if (band.width <= 0 || band.thickness <= 0 || band.wavelength <= 0) {
    return "";
  }
  const half = band.thickness / 2;
  const points = sampleBoundaries(band.width, band.wavelength / 4);
  const first = points[0] ?? 0;
  const last = points[points.length - 1] ?? 0;
  const topY = (x: number): number => waveCenter(x, band) - half;
  const bottomY = (x: number): number => waveCenter(x, band) + half;

  let path = `M${coord(first, precision)} ${coord(topY(first), precision)}`;
  for (let i = 0; i < points.length - 1; i++) {
    const xa = points[i];
    const xb = points[i + 1];
    if (xa === undefined || xb === undefined) {
      continue;
    }
    const h = xb - xa;
    const ya = topY(xa);
    const yb = topY(xb);
    path +=
      `C${coord(xa + h / 3, precision)} ${coord(ya + (waveSlope(xa, band) * h) / 3, precision)} ` +
      `${coord(xb - h / 3, precision)} ${coord(yb - (waveSlope(xb, band) * h) / 3, precision)} ` +
      `${coord(xb, precision)} ${coord(yb, precision)}`;
  }
  path += `L${coord(last, precision)} ${coord(bottomY(last), precision)}`;
  for (let i = points.length - 2; i >= 0; i--) {
    const xa = points[i + 1];
    const xb = points[i];
    if (xa === undefined || xb === undefined) {
      continue;
    }
    const h = xb - xa;
    const ya = bottomY(xa);
    const yb = bottomY(xb);
    path +=
      `C${coord(xa + h / 3, precision)} ${coord(ya - (waveSlope(xa, band) * h) / 3, precision)} ` +
      `${coord(xb - h / 3, precision)} ${coord(yb - (waveSlope(xb, band) * h) / 3, precision)} ` +
      `${coord(xb, precision)} ${coord(yb, precision)}`;
  }
  return `${path}Z`;
}

/**
 * Serializes a wavy ring band following an arc centered in a square viewBox
 * whose side equals `2 * (radius + amplitude + thickness / 2) + padding`.
 * The caller supplies the viewBox origin (`center`) so the same geometry can be
 * rendered in any square viewport.
 */
export function wavyArcBandPath(arc: WaveArc, center: number, precision = 1): string {
  if (arc.sweep <= 0 || arc.thickness <= 0 || arc.radius <= 0) {
    return "";
  }
  const phase = arc.phase ?? 0;
  const half = arc.thickness / 2;
  const segments = Math.max(8, Math.ceil((Math.abs(arc.sweep) / TAU) * SEGMENTS_PER_TURN));
  const step = arc.sweep / segments;

  const point = (index: number, offset: number): [number, number] => {
    const angle = arc.startAngle + step * index;
    const radius = arc.radius + arc.amplitude * Math.sin(arc.waves * angle + phase) + offset;
    return [center + radius * Math.sin(angle), center - radius * Math.cos(angle)];
  };

  let path = "";
  for (let i = 0; i <= segments; i++) {
    const [x, y] = point(i, half);
    path += `${i === 0 ? "M" : "L"}${coord(x, precision)} ${coord(y, precision)}`;
  }
  for (let i = segments; i >= 0; i--) {
    const [x, y] = point(i, -half);
    path += `L${coord(x, precision)} ${coord(y, precision)}`;
  }
  return `${path}Z`;
}
