// Landing assets Worker entrypoint. The Made of Motion video is served directly from
// landing/index.html, so pass requests straight through to static assets.
export default {
  fetch(request, env) {
    return env.ASSETS.fetch(request);
  },
};
