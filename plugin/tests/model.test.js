// Run with: node plugin/tests/model.test.js
const fs = require("fs"), path = require("path"), assert = require("assert")
const src = fs.readFileSync(path.join(__dirname, "../devinblack001.tubedrop/Model.js"), "utf8").replace(/^\.pragma library\s*$/m, "")
const M = new Function(src + "; return { parseStatus, formatSpeed, formatEta, totalSpeed, clip }")()

// A normal reply.
let s = M.parseStatus('{"active":2,"jobs":[{"id":1,"title":"A","state":"running","percent":50.5,"speed_bps":1048576,"eta_s":30},{"id":2,"title":"B","state":"paused","percent":1,"speed_bps":0,"eta_s":null}]}')
assert.strictEqual(s.active, 2); assert.strictEqual(s.jobs[1].eta, -1)
assert.strictEqual(M.formatSpeed(1048576), "1.0 MB/s"); assert.strictEqual(M.formatEta(75), "1m15s")
assert.strictEqual(M.totalSpeed(s.jobs), 1048576)

// At most 10 jobs are kept.
const many = JSON.stringify({ active: 40, jobs: Array.from({ length: 40 }, (_, i) => ({ id: i, title: "t" + i, state: "queued", percent: 0, speed_bps: 0, eta_s: null })) })
assert.strictEqual(M.parseStatus(many).jobs.length, 10)

// Markup-shaped and control-character titles are kept as literal text and bounded.
s = M.parseStatus(JSON.stringify({ active: 1, jobs: [{ id: 1, title: '<img src="https://tracker.example/x">\u001b[31m' + "a".repeat(500), state: "running", percent: 5, speed_bps: 1, eta_s: 1 }] }))
assert(s.jobs[0].title.startsWith('<img src="https://tracker.example/x">'))
assert(!/[\u0000-\u001f]/.test(s.jobs[0].title)); assert(s.jobs[0].title.length <= 200)

// Bidi overrides and zero-width characters are removed.
assert.strictEqual(M.clip("a\u202Eb\u200Bc", 50), "abc")

// Hostile numbers are clamped; unknown states fall back to queued.
s = M.parseStatus('{"active":-5,"jobs":[{"id":1,"title":"x","state":"exploding","percent":1e9,"speed_bps":"NaN","eta_s":-3}]}')
assert.strictEqual(s.active, 0); assert.strictEqual(s.jobs[0].percent, 100); assert.strictEqual(s.jobs[0].state, "queued"); assert.strictEqual(s.jobs[0].speed, 0)

// Anything that is not a status reply is rejected, including oversized text.
for (const bad of ["", "not json", "[]", '{"jobs":5}', "x".repeat(70000)]) assert.strictEqual(M.parseStatus(bad), null)
console.log("model tests passed")
