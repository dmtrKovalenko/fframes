/** Stop waiting even if a media source ignores cancellation. */
export function abortable<T>(
  task: Promise<T>,
  signal: AbortSignal,
  dispose?: () => void
) {
  return new Promise<T>((resolve, reject) => {
    const cancel = () => {
      reject(signal.reason);
      dispose?.();
    };
    if (signal.aborted) cancel();
    else signal.addEventListener("abort", cancel, { once: true });
    task
      .then(resolve, reject)
      .finally(() => signal.removeEventListener("abort", cancel));
  });
}
