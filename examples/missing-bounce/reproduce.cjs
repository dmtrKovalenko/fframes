const {spring, VERSION} = require("remotion");
const {position, config, fps, durationInFrames} = require("./animation.cjs");
const {writeFileSync} = require("node:fs");
const assert = require("node:assert/strict");
const natural = Array.from({length:781}, (_,frame) =>
  spring({fps, config, frame, from:0, to:1000}) - 1000);
const limited = natural.map((_,frame) => position(frame) - 1000);
console.log("Remotion", VERSION, "estimated duration", durationInFrames);
console.log("Frame, natural offset, offset using estimate");
for (const n of [380,381,400,401,442,501,540]) console.log(n,natural[n],limited[n]);
assert.equal(durationInFrames,380);
assert.deepEqual(limited.slice(0,381), natural.slice(0,381));
assert.ok(limited.slice(381).every(x=>x===0));
assert.ok(natural.slice(380,401).every(x=>Math.abs(x)<5));
assert.ok(natural[401]>5 && natural[442]>12);
assert.equal(natural[442], Math.max(...natural.slice(381)));
assert.ok(natural.slice(501).every(x=>Math.abs(x)<5));
writeFileSync("remotion-px.txt",natural.join("\n")+"\n");
writeFileSync("limited-px.txt",limited.join("\n")+"\n");
