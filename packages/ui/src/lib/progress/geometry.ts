// SVG centreline geometry for the wavy progress indicators.
//
// Wavy indicators are stroked, round-capped centre lines rather than filled
// bands. The linear indicator follows a sine wave sampled at real pixel
// coordinates (so the amplitude and wavelength never stretch with the
// container), and the circular indicator follows a radial sine modulation
// around its ring. Dimensions mirror the Material 3 Expressive progress
// tokens: 4dp thickness and track gap, 3dp/40dp/20dp linear wave,
// 1.6dp/15dp circular wave.

/** Stroke thickness shared by the progress indicators (dp -> px at 1x). */
export const PROGRESS_THICKNESS = 4;
/** Gap between the active indicator and the track. */
export const PROGRESS_GAP = 4;

export const LINEAR_WAVY_HEIGHT = 10;
export const LINEAR_WAVY_AMPLITUDE = 3;
export const LINEAR_WAVY_WAVELENGTH = 40;
export const LINEAR_WAVY_INDETERMINATE_WAVELENGTH = 20;
export const LINEAR_WAVY_STOP_SIZE = 4;

/** Wavy ring centre-line radius inside the 48-unit circular viewBox. */
export const CIRCULAR_WAVY_RADIUS = 20;
export const CIRCULAR_WAVY_AMPLITUDE = 1.6;
export const CIRCULAR_WAVY_WAVELENGTH = 15;
/** Whole wave cycles around the ring keep the loop seamless. */
export const CIRCULAR_WAVY_WAVES = 8;

export interface LinearWave {
  /** Inline-start x of the centre line. */
  readonly start: number;
  /** Inline-end x of the centre line. */
  readonly end: number;
  /** Vertical centre of the wave. */
  readonly centerY: number;
  /** Peak offset from `centerY`; zero renders a flat line. */
  readonly amplitude: number;
  /** Length of one full wave in px. */
  readonly wavelength: number;
  /** Horizontal phase shift in px relative to `start`. */
  readonly phase?: number;
}

export interface CircularWave {
  /** Centre-line radius. */
  readonly radius: number;
  /** Radial amplitude; zero renders a flat arc. */
  readonly amplitude: number;
  /** Wave cycles around a full turn (an integer keeps a full ring continuous). */
  readonly waves: number;
  /** Start angle in radians; 0 is 12 o'clock and positive angles run clockwise. */
  readonly startAngle: number;
  /** Arc length in radians. */
  readonly sweep: number;
  /** Phase offset in radians. */
  readonly phase?: number;
}

const TAU = Math.PI * 2;
const LINEAR_SAMPLES_PER_WAVE = 12;
const CIRCULAR_SAMPLES_PER_WAVE = 16;
const LENGTH_SAMPLES_PER_WAVE = 32;

function coord(value: number, precision: number): string {
  const rounded = value.toFixed(precision);
  return Number(rounded) === 0 ? "0" : rounded;
}

/** Serializes an open sine-wave centre line in pixel coordinates. */
export function linearWavePath(wave: LinearWave, precision = 2): string {
  const { start, end, centerY, amplitude, wavelength } = wave;
  if (!(end > start) || !(wavelength > 0)) {
    return "";
  }
  const phase = wave.phase ?? 0;
  const flat = !(amplitude > 0);
  if (flat) {
    return `M${coord(start, precision)} ${coord(centerY, precision)}L${coord(end, precision)} ${coord(centerY, precision)}`;
  }
  const segments = Math.max(1, Math.ceil(((end - start) / wavelength) * LINEAR_SAMPLES_PER_WAVE));
  let path = "";
  for (let index = 0; index <= segments; index++) {
    const x = start + ((end - start) * index) / segments;
    const y = centerY + amplitude * Math.sin((TAU * (x - start - phase)) / wavelength);
    path += `${index === 0 ? "M" : "L"}${coord(x, precision)} ${coord(y, precision)}`;
  }
  return path;
}

/** Arc length of a linear wave between `start` and `end` (flat length when amplitude is zero). */
export function linearWaveLength(wave: LinearWave): number {
  const { start, end, amplitude, wavelength } = wave;
  if (!(end > start) || !(wavelength > 0)) {
    return 0;
  }
  if (!(amplitude > 0)) {
    return end - start;
  }
  const samples = Math.max(8, Math.ceil(((end - start) / wavelength) * LENGTH_SAMPLES_PER_WAVE));
  const step = (end - start) / samples;
  let length = 0;
  let previousY = 0;
  for (let index = 0; index <= samples; index++) {
    const x = start + step * index;
    const y = amplitude * Math.sin((TAU * (x - start)) / wavelength);
    if (index > 0) {
      length += Math.hypot(step, y - previousY);
    }
    previousY = y;
  }
  return length;
}

/**
 * Serializes the wavy circular centre line as an open arc around `(centerX, centerY)`.
 * Wave cycles are counted from `startAngle` so 0 starts on the nominal radius.
 */
export function circularWavePath(
  wave: CircularWave,
  centerX: number,
  centerY: number,
  precision = 2,
): string {
  const { radius, amplitude, waves, startAngle, sweep } = wave;
  if (!(radius > 0) || !Number.isFinite(sweep) || sweep === 0) {
    return "";
  }
  const phase = wave.phase ?? 0;
  const flat = !(amplitude > 0) || !(waves > 0);
  const cycles = Math.max(1, (Math.abs(sweep) / TAU) * Math.max(1, waves));
  const segments = Math.max(2, Math.ceil(cycles * CIRCULAR_SAMPLES_PER_WAVE));
  let path = "";
  for (let index = 0; index <= segments; index++) {
    const offset = (sweep * index) / segments;
    const angle = startAngle + offset;
    const radial = flat ? radius : radius + amplitude * Math.sin(waves * offset + phase);
    const x = centerX + radial * Math.sin(angle);
    const y = centerY - radial * Math.cos(angle);
    path += `${index === 0 ? "M" : "L"}${coord(x, precision)} ${coord(y, precision)}`;
  }
  return path;
}

/** Arc length of the circular wave centre line over `sweep` radians. */
export function circularWaveLength(wave: CircularWave): number {
  const { radius, amplitude, waves, sweep } = wave;
  if (!(radius > 0) || !Number.isFinite(sweep) || sweep === 0) {
    return 0;
  }
  const flat = !(amplitude > 0) || !(waves > 0);
  if (flat) {
    return Math.abs(sweep) * radius;
  }
  const samples = Math.max(
    8,
    Math.ceil((Math.abs(sweep) / TAU) * Math.max(1, waves) * LENGTH_SAMPLES_PER_WAVE),
  );
  const step = sweep / samples;
  let length = 0;
  const point = (index: number): [number, number] => {
    const offset = step * index;
    const radial = radius + amplitude * Math.sin(waves * offset);
    const angle = offset;
    return [radial * Math.sin(angle), -radial * Math.cos(angle)];
  };
  let [previousX, previousY] = point(0);
  for (let index = 1; index <= samples; index++) {
    const [x, y] = point(index);
    length += Math.hypot(x - previousX, y - previousY);
    previousX = x;
    previousY = y;
  }
  return length;
}
