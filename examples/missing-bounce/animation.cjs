const {spring, measureSpring} = require('remotion');

const fps = 60;
const config = {mass: 1, stiffness: 2, damping: 1.2};
const durationInFrames = measureSpring({fps, config});

const position = (frame) => spring({
  frame, fps, config,
  from: 0, to: 1000,
  durationInFrames,
});

module.exports = {position, config, fps, durationInFrames};
