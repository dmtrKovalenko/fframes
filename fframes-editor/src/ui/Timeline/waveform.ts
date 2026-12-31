// AudioBuffers belong to the project and are replaced when the source changes.
// Each cached page holds a peak per block and one for the whole page.
const blockSize = 256;
const blocksPerPage = 128;
const pageSize = blockSize * blocksPerPage;
const cache = new WeakMap<AudioBuffer, Map<number, Float32Array>>();
let scratch: Float32Array | undefined;

function scan(
  buffer: AudioBuffer,
  start: number,
  end: number,
  blocks?: Float32Array
) {
  // Playback can detach getChannelData views between animation frames.
  scratch ??= new Float32Array(pageSize);
  const data = scratch.subarray(0, end - start);
  let peak = 0;
  for (let channel = 0; channel < buffer.numberOfChannels; channel++) {
    buffer.copyFromChannel(data, channel, start);
    for (let i = 0; i < data.length; i += blockSize) {
      let value = 0;
      const limit = Math.min(i + blockSize, data.length);
      for (let j = i; j < limit; j++) {
        const sample = Math.abs(data[j]);
        if (sample > value) value = sample;
      }
      if (blocks) {
        const index = i / blockSize;
        blocks[index] = Math.max(blocks[index], value);
      }
      peak = Math.max(peak, value);
    }
  }
  return peak;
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
  let lookups = 0;
  for (let i = 0; i < length; i++) {
    let from = Math.max(0, Math.floor(offset + stride * i));
    const to = Math.min(buffer.length, Math.ceil(offset + stride * (i + 1)));
    let peak = 0;
    while (from < to) {
      // At high zoom and at the edges of a column, read only visible samples.
      if (from % blockSize || to - from < blockSize || stride < 2 * blockSize) {
        const end =
          stride < 2 * blockSize
            ? to
            : Math.min(to, from + blockSize - (from % blockSize));
        peak = Math.max(peak, scan(buffer, from, end));
        from = end;
        continue;
      }

      const page = from - (from % pageSize);
      let blocks = pages.get(page);
      if (!blocks) {
        blocks = new Float32Array(blocksPerPage + 1);
        blocks[blocksPerPage] = scan(
          buffer,
          page,
          Math.min(buffer.length, page + pageSize),
          blocks
        );
        pages.set(page, blocks);
        yield;
      }
      const whole = from === page && to - from >= pageSize;
      const index = whole ? blocksPerPage : (from - page) / blockSize;
      peak = Math.max(peak, blocks[index]);
      from += whole ? pageSize : blockSize;
      // Even a single column can span hours in a collapsed lane.
      if (++lookups % 1024 === 0) yield;
    }
    draw(i, peak);
    if ((i + 1) % 32 === 0) yield;
  }
}

// Share a frame budget across clips, including clips on different lanes.
const jobs = new Set<() => boolean>();
let requested = false;
function paint() {
  const deadline = performance.now() + 4;
  try {
    // Reinsert unfinished jobs at the back so visible clips take turns.
    for (const job of jobs) {
      jobs.delete(job);
      if (!job()) jobs.add(job);
      if (performance.now() >= deadline) break;
    }
  } finally {
    // A failed read in one clip must not stall other clips or projects.
    requested = jobs.size > 0;
    if (requested) requestAnimationFrame(paint);
  }
}

export function drawWaveform(
  buffer: AudioBuffer,
  offset: number,
  stride: number,
  length: number,
  current: () => boolean,
  draw: (column: number, peak: number) => void
) {
  const iterator = columns(buffer, offset, stride, length, draw);
  const job = () => !current() || !!iterator.next().done;
  jobs.add(job);
  if (!requested) {
    requested = true;
    requestAnimationFrame(paint);
  }
  return () => {
    jobs.delete(job);
  };
}
