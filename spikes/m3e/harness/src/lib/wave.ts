/**
 * Wavy progress band geometry shared by the SVG and Canvas renderers.
 *
 * The band is the constant-thickness region around a sine center line. A sine
 * period is split into quarter-wavelength cubic segments using endpoint
 * tangents, which keeps the curves smooth while remaining cheap to rebuild
 * every frame as the wave phase advances.
 */

export interface WaveBand {
  readonly width: number;
  readonly height: number;
  readonly amplitude: number;
  readonly wavelength: number;
  readonly thickness: number;
  readonly phase: number;
}

const TAU = Math.PI * 2;

function waveCenter(x: number, band: WaveBand): number {
  const angle = (TAU * (x - band.phase)) / band.wavelength;
  return band.height / 2 + band.amplitude * Math.sin(angle);
}

function waveSlope(x: number, band: WaveBand): number {
  const angle = (TAU * (x - band.phase)) / band.wavelength;
  return band.amplitude * (TAU / band.wavelength) * Math.cos(angle);
}

function sampleBoundaries(width: number, step: number): number[] {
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

/** Serializes the closed wavy band outline as an SVG path string. */
export function waveBandPath(band: WaveBand, precision = 1): string {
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
      `C${coord(xa + h / 3, precision)} ${coord(ya + (waveSlope(xa, band) * h) / 3, precision)} ` +
      `${coord(xb - h / 3, precision)} ${coord(yb - (waveSlope(xb, band) * h) / 3, precision)} ` +
      `${coord(xb, precision)} ${coord(yb, precision)}`;
  }
  return `${path}Z`;
}

/** Traces the same closed wavy band outline directly into a 2D canvas path. */
export function traceWaveBand(ctx: CanvasRenderingContext2D, band: WaveBand): void {
  const half = band.thickness / 2;
  const points = sampleBoundaries(band.width, band.wavelength / 4);
  const first = points[0] ?? 0;
  const last = points[points.length - 1] ?? 0;
  const topY = (x: number): number => waveCenter(x, band) - half;
  const bottomY = (x: number): number => waveCenter(x, band) + half;

  ctx.moveTo(first, topY(first));
  for (let i = 0; i < points.length - 1; i++) {
    const xa = points[i];
    const xb = points[i + 1];
    if (xa === undefined || xb === undefined) {
      continue;
    }
    const h = xb - xa;
    const ya = topY(xa);
    const yb = topY(xb);
    ctx.bezierCurveTo(
      xa + h / 3,
      ya + (waveSlope(xa, band) * h) / 3,
      xb - h / 3,
      yb - (waveSlope(xb, band) * h) / 3,
      xb,
      yb,
    );
  }
  ctx.lineTo(last, bottomY(last));
  for (let i = points.length - 2; i >= 0; i--) {
    const xa = points[i + 1];
    const xb = points[i];
    if (xa === undefined || xb === undefined) {
      continue;
    }
    const h = xb - xa;
    const ya = bottomY(xa);
    const yb = bottomY(xb);
    ctx.bezierCurveTo(
      xa + h / 3,
      ya + (waveSlope(xa, band) * h) / 3,
      xb - h / 3,
      yb - (waveSlope(xb, band) * h) / 3,
      xb,
      yb,
    );
  }
  ctx.closePath();
}
