const blockSize = 256;
const pageSize = 128 * blockSize;
// Peaks per block, by the first sample of a page. A replaced source has a new buffer.
const cache = new WeakMap<AudioBuffer, Map<number, Float32Array>>();
const scratch = new Float32Array(pageSize);

/** The peak across the channels of every `step` samples, for up to a page of samples. */
function peaks(buffer: AudioBuffer, start: number, end: number, step: number) {
  const result = new Float32Array(Math.ceil((end - start) / step));
  const data = scratch.subarray(0, end - start);
  for (let channel = 0; channel < buffer.numberOfChannels; channel++) {
    // Playback can detach getChannelData views between animation frames.
    buffer.copyFromChannel(data, channel, start);
    for (let i = 0; i < result.length; i++) {
      const limit = Math.min((i + 1) * step, data.length);
      let peak = result[i];
      for (let j = i * step; j < limit; j++) {
        const sample = Math.abs(data[j]);
        if (sample > peak) peak = sample;
      }
      result[i] = peak;
    }
  }
  return result;
}

function* columns(
  buffer: AudioBuffer,
  offset: number,
  stride: number,
  length: number,
  draw: (column: number, peak: number) => void
) {
  let pages = cache.get(buffer);
  if (!pages) {
    pages = new Map();
    cache.set(buffer, pages);
  }
  // Read narrow columns directly. Wider ones combine cached blocks.
  const step = stride < 2 * blockSize ? pageSize : blockSize;
  for (let i = 0; i < length; i++) {
    let from = Math.max(0, Math.floor(offset + stride * i));
    const to = Math.min(buffer.length, Math.ceil(offset + stride * (i + 1)));
    let peak = 0;
    while (from < to) {
      const end = Math.min(to, from + step - (from % step));
      if (end - from < blockSize || step === pageSize) {
        peak = Math.max(peak, peaks(buffer, from, end, step)[0]);
      } else {
        const page = from - (from % pageSize);
        let blocks = pages.get(page);
        if (!blocks) {
          const pageEnd = Math.min(buffer.length, page + pageSize);
          blocks = peaks(buffer, page, pageEnd, blockSize);
          pages.set(page, blocks);
          yield;
        }
        peak = Math.max(peak, blocks[(from - page) / blockSize]);
      }
      from = end;
    }
    draw(i, peak);
    if ((i + 1) % 32 === 0) yield;
  }
}

// All clips share one time budget per animation frame.
const jobs = new Set<Generator>();
let requested = false;

function paint() {
  const deadline = performance.now() + 4;
  try {
    // Unfinished jobs go to the back, so the visible clips take turns.
    for (const job of jobs) {
      jobs.delete(job);
      if (!job.next().done) jobs.add(job);
      if (performance.now() >= deadline) break;
    }
  } finally {
    // A failed read in one clip must not stall the others.
    requested = jobs.size > 0;
    if (requested) requestAnimationFrame(paint);
  }
}

/** Draws the peak of every column over the next frames. Returns a function that stops it. */
export function drawWaveform(
  buffer: AudioBuffer,
  offset: number,
  stride: number,
  length: number,
  draw: (column: number, peak: number) => void
) {
  const job = columns(buffer, offset, stride, length, draw);
  jobs.add(job);
  if (!requested) {
    requested = true;
    // Start before the browser paints the cleared canvas.
    queueMicrotask(paint);
  }
  return () => {
    jobs.delete(job);
  };
}
