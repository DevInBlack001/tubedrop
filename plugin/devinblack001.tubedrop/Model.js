.pragma library

// Everything the daemon reports is untrusted text: bound the payload, the
// number of jobs and the length of every string before it reaches the UI.

var MAX_PAYLOAD = 64 * 1024
var MAX_JOBS = 10
var MAX_TITLE = 200

function clip(s, n) {
  s = String(s === undefined || s === null ? "" : s)
  s = s.replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]/g, "")
  return s.length > n ? s.slice(0, n - 1) + "…" : s
}

function num(v, lo, hi) {
  v = Number(v)
  if (!isFinite(v)) return lo
  return Math.min(hi, Math.max(lo, v))
}

// Returns { active, jobs: [...] } or null when the text is not a status reply.
function parseStatus(raw) {
  raw = String(raw || "")
  if (raw.length === 0 || raw.length > MAX_PAYLOAD) return null
  var data
  try { data = JSON.parse(raw) } catch (e) { return null }
  if (!data || typeof data !== "object" || !Array.isArray(data.jobs)) return null
  var jobs = []
  for (var i = 0; i < data.jobs.length && jobs.length < MAX_JOBS; i++) {
    var j = data.jobs[i]
    if (!j || typeof j !== "object") continue
    var state = (j.state === "running" || j.state === "paused" || j.state === "queued") ? j.state : "queued"
    jobs.push({
      id: num(j.id, 0, Number.MAX_SAFE_INTEGER),
      title: clip(j.title, MAX_TITLE),
      state: state,
      percent: num(j.percent, 0, 100),
      speed: num(j.speed_bps, 0, 1e12),
      eta: (j.eta_s === null || j.eta_s === undefined) ? -1 : num(j.eta_s, 0, 1e9)
    })
  }
  return { active: num(data.active, 0, 1e6), jobs: jobs }
}

function formatSpeed(bps) {
  if (!(bps > 0)) return ""
  if (bps >= 1048576) return (bps / 1048576).toFixed(1) + " MB/s"
  return Math.round(bps / 1024) + " KB/s"
}

function formatEta(s) {
  if (s === undefined || s < 0) return ""
  if (s >= 3600) return Math.floor(s / 3600) + "h" + ("0" + Math.floor((s % 3600) / 60)).slice(-2) + "m"
  if (s >= 60) return Math.floor(s / 60) + "m" + ("0" + Math.floor(s % 60)).slice(-2) + "s"
  return Math.floor(s) + "s"
}

function totalSpeed(jobs) {
  var t = 0
  for (var i = 0; i < jobs.length; i++) t += jobs[i].state === "running" ? jobs[i].speed : 0
  return t
}
